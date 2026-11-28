pub(crate) mod local_redirect;
pub mod session;

use axum::Form;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Redirect, Response};
use local_redirect::LocalRedirect;
use maud::{Markup, html};
use rostra_core::id::{RostraId, RostraIdSecretKey};
use rostra_util_error::FmtCompact as _;
use serde::Deserialize;
use session::{OptionalUserSession, SESSION_KEY, UserSessionData};
use snafu::ResultExt as _;
use tower_sessions::Session;

use super::{Maud, fragment, recovery};
use crate::error::{
    OtherSnafu, PublicKeyMissingSnafu, RequestResult, UnlockResult, UnlockSnafu, UserErrorResponse,
};
use crate::serde_util::empty_string_as_none;
use crate::util::extractors::AjaxRequest;
use crate::{SessionToken, SharedState, UiState};

#[derive(Deserialize)]
pub struct RedirectQuery {
    redirect: Option<String>,
    #[serde(default)]
    trust_server: bool,
}

pub async fn get(
    state: State<SharedState>,
    OptionalUserSession(existing_session): OptionalUserSession,
    AjaxRequest(is_ajax): AjaxRequest,
    Query(query): Query<RedirectQuery>,
) -> RequestResult<impl IntoResponse> {
    // AJAX requests arrive here after fetch() auto-follows a 303 redirect
    // from an auth-required route. Returning another 303 would cause an
    // infinite loop (the X-Alpine-Request header is preserved across
    // redirects). Instead, return 401 JSON so the JS error handler can
    // show a toast and navigate to the login page.
    if is_ajax {
        return Ok((
            StatusCode::UNAUTHORIZED,
            super::AppJson(UserErrorResponse {
                message: "Session expired. Please log in again.".to_string(),
            }),
        )
            .into_response());
    }

    // Pre-populate the RostraId field if we have existing session data
    let existing_id = existing_session.map(|s| s.id());

    let redirect = query.redirect.as_deref().and_then(LocalRedirect::parse);
    let page = Maud(
        state
            .unlock_page(
                existing_id,
                None,
                None,
                redirect.as_ref(),
                query.trust_server,
            )
            .await?,
    )
    .into_response();
    Ok(if state.recovery_transport_secure() {
        recovery::sensitive_response(page)
    } else {
        page
    })
}

#[derive(Deserialize)]
pub struct Input {
    #[serde(rename = "username")]
    #[serde(deserialize_with = "empty_string_as_none")]
    rostra_id: Option<RostraId>,
    #[serde(rename = "password")]
    #[serde(default)]
    #[serde(deserialize_with = "empty_string_as_none")]
    mnemonic: Option<RostraIdSecretKey>,
    #[serde(default)]
    trust_server: bool,
    #[serde(default)]
    #[serde(deserialize_with = "empty_string_as_none")]
    redirect: Option<String>,
}

impl Input {
    fn rostra_id(&self) -> UnlockResult<RostraId> {
        self.rostra_id
            .or_else(|| self.mnemonic.map(|m| m.id()))
            .ok_or_else(|| PublicKeyMissingSnafu.build())
    }
}

pub async fn post_unlock(
    state: State<SharedState>,
    session: Session,
    Form(form): Form<Input>,
) -> RequestResult<Response> {
    if form.mnemonic.is_some() && !form.trust_server {
        return Ok((
            StatusCode::BAD_REQUEST,
            "Secret upload requires explicit server trust.",
        )
            .into_response());
    }
    let redirect_path = form.redirect.as_deref().and_then(LocalRedirect::parse);
    let rostra_id = form.rostra_id().context(UnlockSnafu)?;

    // 1. Load the client and unlock if secret provided
    let secret_key_opt = match state.unlock(rostra_id, form.mnemonic).await {
        Ok(secret) => secret,
        Err(e) => {
            let error_message = e.fmt_compact().to_string();
            return Ok(recovery::sensitive_response(Maud(
                state
                    .unlock_page(
                        form.rostra_id,
                        form.mnemonic,
                        html! {
                            span ."o-unlockScreen_notice" { (error_message)}
                        },
                        redirect_path.as_ref(),
                        form.trust_server,
                    )
                    .await?,
            )));
        }
    };

    // 2. Insert session data and save to store
    if let Some(old) = SessionToken::from_session(&session) {
        state.set_session_secret(old, None);
    }
    session.clear().await;
    session.cycle_id().await.boxed().context(OtherSnafu)?;
    session
        .insert(SESSION_KEY, &UserSessionData::new(rostra_id))
        .await
        .boxed()
        .context(OtherSnafu)?;
    session.save().await.boxed().context(OtherSnafu)?;

    // 3. Get session ID (now available after save) and store secret
    if let Some(session_token) = SessionToken::from_session(&session) {
        state.set_session_secret(session_token, secret_key_opt);

        // 4. Opportunistically clean up secrets for expired sessions (neighbors
        //    only)
        state.gc_secrets(session_token).await;
    }

    // 5. Redirect to the original path if provided, otherwise to root
    let target = redirect_path.as_ref().map_or("/", LocalRedirect::as_str);
    Ok(Redirect::to(target).into_response())
}

pub async fn logout(
    state: State<SharedState>,
    session: Session,
) -> RequestResult<impl IntoResponse> {
    if let Some(token) = SessionToken::from_session(&session) {
        state.set_session_secret(token, None);
    }
    session.delete().await.boxed().context(OtherSnafu)?;

    // Use standard HTTP redirect for Alpine-ajax
    Ok(Redirect::to("/unlock").into_response())
}

impl UiState {
    async fn unlock_page(
        &self,
        current_rostra_id: Option<RostraId>,
        _current_secret_key: Option<RostraIdSecretKey>,
        notification: impl Into<Option<Markup>>,
        redirect: Option<&LocalRedirect>,
        trust_server: bool,
    ) -> RequestResult<Markup> {
        let notification = notification.into();
        let mode_switch = {
            let mut query = url::form_urlencoded::Serializer::new(String::new());
            if let Some(redirect) = redirect {
                query.append_pair("redirect", redirect.as_str());
            }
            if !trust_server {
                query.append_pair("trust_server", "true");
            }
            let query = query.finish();
            if query.is_empty() {
                "/unlock".to_owned()
            } else {
                format!("/unlock?{query}")
            }
        };
        let can_create_account =
            self.recovery_transport_secure() && self.browser_identity_available;
        let create_account_button = if can_create_account {
            fragment::button("o-unlockScreen__generateButton", "Create Account")
                .button_type("button")
                .requires_js(true)
                .call()
        } else {
            fragment::button("o-unlockScreen__generateButton", "Create Account")
                .button_type("button")
                .disabled(true)
                .title("Account creation requires the browser signing module and HTTPS or loopback-only access.")
                .requires_js(true)
                .call()
        };
        let content = html! {
            div id="unlock-screen" ."o-unlockScreen" {

                form ."o-unlockScreen__form"
                    action="/unlock"
                    method="post"
                    autocomplete="on"
                    data-server-trusted=[trust_server.then_some("true")]
                {
                    @if let Some(redirect_path) = redirect {
                        input type="hidden" name="redirect" value=(redirect_path) {}
                    }
                    @if let Some(n) = notification {
                        (n)
                    }
                    div ."o-unlockScreen__header" {
                        h4 { "Login to Rostra" }
                        p ."u-requiresJs"[!trust_server] {
                            "Provide existing RostraID (public key) only to log in in read-only mode,"
                        }
                        p ."u-requiresJs"[!trust_server] {
                            "or Rostra secret passphrase to log in normally."
                        }
                        @if !trust_server {
                            noscript {
                                p { "Use your Rostra ID (public key) for read-only access." }
                            }
                        }
                        @if can_create_account {
                            p ."u-requiresJs" {
                                "Create Account to generate a new Rostra identity. Save its recovery phrase in your password manager."
                            }
                        }
                    }
                    div ."o-unlockScreen__idLine" {
                        input ."o-unlockScreen__id"
                            type="text"
                            name="username"
                            placeholder="Id (Public Key)"
                            aria-label="Rostra ID"
                            autocomplete="username"
                            title="Id is a single, long string of characters encoding your public identifier"
                            value=(current_rostra_id.map(|id| id.to_string()).unwrap_or_default())
                            autofocus
                            {}
                        (fragment::button("o-unlockScreen__unlockButton", "Login").call())
                    }
                    div ."o-unlockScreen__mnemonicLine" ."u-requiresJs"[!trust_server] {
                        input ."o-unlockScreen__mnemonic"
                            id="unlock-phrase"
                            type="password"
                            name=[trust_server.then_some("password")]
                            autocomplete="current-password"
                            placeholder="Mnemonic (Secret Key) - if empty, read-only mode"
                            aria-label="Recovery phrase (blank for read-only)"
                            title="The mnemonic is a 24-word phrase encoding your identity's secret key"
                            {}
                        (fragment::button("o-unlockScreen__roButton", "Clear\u{a0}secret")
                            .button_type("button")
                            .onclick("document.getElementById('unlock-phrase').value = '';")
                            .title("Clear the mnemonic to login in read-only mode")
                            .requires_js(true)
                            .call())
                    }
                    div ."o-unlockScreen__unlockLine" {
                        (create_account_button)
                    }
                    @if trust_server {
                        input type="hidden" name="trust_server" value="true" {}
                        p {
                            "Logging in sends your secret passphrase to this server."
                        }
                        a href=(mode_switch) { "Use browser-only login instead" }
                    } @else {
                        label ."u-requiresJs" {
                            input type="checkbox" id="trust-server" name="trust_server" value="true" {}
                            " Trust this server with my secret passphrase"
                        }
                    }
                    noscript {
                        @if !trust_server {
                            a href=(mode_switch) { "Trust this server with my secret passphrase" }
                        }
                    }
                    p id="identity-status" role="status" aria-live="polite" {}
                }
                @if self.browser_identity_available && !self.recovery_transport_secure() {
                    p ."o-unlockScreen_notice" { "Creating an account requires HTTPS or loopback access." }
                }
            }
        };
        self.render_html_page("Sign in", content, None, None, None, false)
            .await
    }
}
