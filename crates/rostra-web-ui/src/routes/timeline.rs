use std::collections::{HashMap, HashSet};
use std::time::Duration;

use axum::Form;
use axum::extract::ws::WebSocket;
use axum::extract::{OriginalUri, Path, Query, State, WebSocketUpgrade};
use axum::response::IntoResponse;
use maud::{Markup, html};
use rostra_client::ClientRef;
use rostra_client_db::IdSocialProfileRecord;
use rostra_client_db::news::NewsRankPaginationCursor;
use rostra_client_db::social::{
    EventPaginationCursor, ReceivedAtPaginationCursor, SocialPostRecord,
};
use rostra_core::event::{EventKind, PersonasTagsSelector, SocialPost, content_kind};
use rostra_core::id::{RostraId, ToShort as _};
use rostra_core::{ExternalEventId, ShortEventId, Timestamp};
use rostra_util_error::FmtCompact as _;
use serde::Deserialize;
use tower_cookies::Cookies;
use tracing::debug;

use super::super::error::{
    BadRequestSnafu, ReadOnlyModeSnafu, RequestError, RequestResult, UserRequestError,
};
use super::cookies::CookiesExt as _;
use super::unlock::session::{RoMode, UserSession};
use super::{Maud, fragment};
use crate::html_utils::re_typeset;
use crate::layout::{FeedLinks, OpenGraphMeta};
use crate::routes::url::{
    EventPathId, profile_feed_url, profile_followers_url, profile_following_url, profile_posts_url,
    profile_replies_url, profile_url, redirect_to_canonical, replies_url,
};
use crate::util::extractors::AjaxRequest;
use crate::{LOG_TARGET, SharedState, UiState};

#[derive(Default, Clone, Copy)]
pub struct PendingCounts {
    pub followees: usize,
    pub network: usize,
    pub notifications: usize,
    pub shoutbox: usize,
    pub messages: usize,
}

/// Which left-navigation column a timeline page should render.
pub(crate) enum TimelineNavbar {
    SelfTimeline {
        hide_new_post_form: bool,
        show_news_post_form: bool,
    },
    Profile(RostraId),
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum TimelineViewTab {
    #[default]
    Posts,
    About,
    Followers,
    Following,
}

fn news_vote_controls_html_id(post_id: ExternalEventId) -> String {
    format!(
        "news-vote-{}-{}",
        post_id.rostra_id().to_short(),
        post_id.event_id().to_short()
    )
}

#[derive(Deserialize)]
pub struct TimelinePaginationInput {
    pub ts: Option<Timestamp>,
    pub seq: Option<u64>,
    pub event_id: Option<ShortEventId>,
    pub score: Option<i64>,
    pub post_id: Option<ExternalEventId>,
    pub tab: Option<String>,
}

pub async fn get_followees(
    state: State<SharedState>,
    session: UserSession,
    mut cookies: Cookies,
    AjaxRequest(is_ajax): AjaxRequest,
    Query(form): Query<TimelinePaginationInput>,
) -> RequestResult<impl IntoResponse> {
    let pagination = form.ts.and_then(|ts| {
        form.event_id
            .map(|event_id| TimelineCursor::EventTime(EventPaginationCursor { ts, event_id }))
    });
    let view_tab = if form.tab.as_deref() == Some("about") {
        TimelineViewTab::About
    } else {
        TimelineViewTab::Posts
    };
    Ok(Maud(
        state
            .render_timeline_page_with_tab(
                TimelineNavbar::SelfTimeline {
                    hide_new_post_form: false,
                    show_news_post_form: false,
                },
                pagination,
                &session,
                &mut cookies,
                TimelineMode::Followees,
                is_ajax,
                None,
                None,
                view_tab,
            )
            .await?,
    ))
}

pub async fn get_mutual(
    state: State<SharedState>,
    session: UserSession,
    mut cookies: Cookies,
    AjaxRequest(is_ajax): AjaxRequest,
    Query(form): Query<TimelinePaginationInput>,
) -> RequestResult<impl IntoResponse> {
    let pagination = form.ts.and_then(|ts| {
        form.event_id
            .map(|event_id| TimelineCursor::EventTime(EventPaginationCursor { ts, event_id }))
    });
    let view_tab = if form.tab.as_deref() == Some("about") {
        TimelineViewTab::About
    } else {
        TimelineViewTab::Posts
    };
    Ok(Maud(
        state
            .render_timeline_page_with_tab(
                TimelineNavbar::SelfTimeline {
                    hide_new_post_form: false,
                    show_news_post_form: false,
                },
                pagination,
                &session,
                &mut cookies,
                TimelineMode::Mutual,
                is_ajax,
                None,
                None,
                view_tab,
            )
            .await?,
    ))
}

pub async fn get_follow_power2(
    state: State<SharedState>,
    session: UserSession,
    mut cookies: Cookies,
    AjaxRequest(is_ajax): AjaxRequest,
    Query(form): Query<TimelinePaginationInput>,
) -> RequestResult<impl IntoResponse> {
    let pagination = form.ts.and_then(|ts| {
        form.event_id
            .map(|event_id| TimelineCursor::EventTime(EventPaginationCursor { ts, event_id }))
    });
    let view_tab = if form.tab.as_deref() == Some("about") {
        TimelineViewTab::About
    } else {
        TimelineViewTab::Posts
    };
    Ok(Maud(
        state
            .render_timeline_page_with_tab(
                TimelineNavbar::SelfTimeline {
                    hide_new_post_form: false,
                    show_news_post_form: false,
                },
                pagination,
                &session,
                &mut cookies,
                TimelineMode::FollowPower2,
                is_ajax,
                None,
                None,
                view_tab,
            )
            .await?,
    ))
}

pub async fn get_network(
    state: State<SharedState>,
    session: UserSession,
    mut cookies: Cookies,
    AjaxRequest(is_ajax): AjaxRequest,
    Query(form): Query<TimelinePaginationInput>,
) -> RequestResult<impl IntoResponse> {
    let pagination = form.ts.and_then(|ts| {
        form.event_id
            .map(|event_id| TimelineCursor::EventTime(EventPaginationCursor { ts, event_id }))
    });
    Ok(Maud(
        state
            .render_timeline_page(
                TimelineNavbar::SelfTimeline {
                    hide_new_post_form: false,
                    show_news_post_form: false,
                },
                pagination,
                &session,
                &mut cookies,
                TimelineMode::Network,
                is_ajax,
                None,
                None,
            )
            .await?,
    ))
}

pub async fn get_news(
    state: State<SharedState>,
    session: UserSession,
    mut cookies: Cookies,
    AjaxRequest(is_ajax): AjaxRequest,
    Query(form): Query<TimelinePaginationInput>,
) -> RequestResult<impl IntoResponse> {
    let pagination = form.score.and_then(|score| {
        form.post_id
            .map(|post_id| TimelineCursor::NewsRank(NewsRankPaginationCursor { score, post_id }))
    });
    Ok(Maud(
        state
            .render_timeline_page(
                TimelineNavbar::SelfTimeline {
                    hide_new_post_form: true,
                    show_news_post_form: true,
                },
                pagination,
                &session,
                &mut cookies,
                TimelineMode::News,
                is_ajax,
                None,
                None,
            )
            .await?,
    ))
}

#[derive(Deserialize)]
pub struct NewsVoteInput {
    post_id: ExternalEventId,
    vote: String,
}

pub async fn post_news_vote(
    state: State<SharedState>,
    session: UserSession,
    Form(form): Form<NewsVoteInput>,
) -> RequestResult<impl IntoResponse> {
    let upvote = match form.vote.as_str() {
        "up" => Some(true),
        "down" => Some(false),
        "clear" => None,
        _ => {
            return Err(RequestError::User {
                source: BadRequestSnafu {
                    message: "Invalid vote".to_string(),
                }
                .build(),
            });
        }
    };
    let id_secret = state
        .signer(session.session_token())
        .ok_or_else(|| ReadOnlyModeSnafu.build())?;
    let client_handle = state.client(session.id()).await?;
    let client_ref = client_handle.client_ref()?;
    client_ref
        .set_social_vote(id_secret, form.post_id, upvote)
        .await?;
    let vote_sum = client_ref.db().get_social_vote_sum(form.post_id).await;
    let self_vote = client_ref
        .get_self_social_vote(form.post_id)
        .await
        .flatten();

    Ok(Maud(state.render_news_vote_controls(
        form.post_id,
        vote_sum,
        self_vote,
        state.ro_mode(&session),
    )))
}

pub async fn get_notifications(
    state: State<SharedState>,
    session: UserSession,
    mut cookies: Cookies,
    AjaxRequest(is_ajax): AjaxRequest,
    Query(form): Query<TimelinePaginationInput>,
) -> RequestResult<impl IntoResponse> {
    let pagination = form.ts.and_then(|ts| {
        form.seq
            .map(|seq| TimelineCursor::ReceivedTime(ReceivedAtPaginationCursor { ts, seq }))
    });
    Ok(Maud(
        state
            .render_timeline_page(
                TimelineNavbar::SelfTimeline {
                    hide_new_post_form: false,
                    show_news_post_form: false,
                },
                pagination,
                &session,
                &mut cookies,
                TimelineMode::Notifications,
                is_ajax,
                None,
                None,
            )
            .await?,
    ))
}

#[derive(Deserialize, Default)]
pub struct UpdatesQuery {
    pub followees: Option<usize>,
    pub network: Option<usize>,
    pub notifications: Option<usize>,
    pub shoutbox: Option<usize>,
    pub messages: Option<usize>,
    /// If true, we're on the shoutbox page - skip shoutbox counter updates
    pub on_shoutbox: Option<bool>,
}

pub async fn get_updates(
    state: State<SharedState>,
    ws: WebSocketUpgrade,
    session: UserSession,
    Form(query): Form<UpdatesQuery>,
) -> impl IntoResponse {
    let pending = PendingCounts {
        followees: query.followees.unwrap_or(0),
        network: query.network.unwrap_or(0),
        notifications: query.notifications.unwrap_or(0),
        shoutbox: query.shoutbox.unwrap_or(0),
        messages: query.messages.unwrap_or(0),
    };
    let on_shoutbox = query.on_shoutbox.unwrap_or(false);
    ws.on_upgrade(move |ws| async move {
        let _ = state
            .handle_get_updates(ws, &session, pending, on_shoutbox)
            .await
            .inspect_err(|err| {
                debug!(target: LOG_TARGET, err=%err.fmt_compact(), "WS handler failed");
            });
    })
}

pub async fn get_post_replies(
    state: State<SharedState>,
    session: UserSession,
    AjaxRequest(is_ajax): AjaxRequest,
    OriginalUri(original_uri): OriginalUri,
    Path((post_thread_id, event_id)): Path<(EventPathId, EventPathId)>,
) -> RequestResult<impl IntoResponse> {
    let client_handle = state.client(session.id()).await?;
    let client_ref = client_handle.client_ref()?;
    let post_thread_is_full = matches!(post_thread_id, EventPathId::Full(_));
    let event_is_full = matches!(event_id, EventPathId::Full(_));
    let post_thread_id = post_thread_id
        .resolve(client_ref.db())
        .await
        .ok_or_else(|| RequestError::User {
            source: UserRequestError::SomethingNotFound,
        })?;
    let event_id = event_id
        .resolve(client_ref.db())
        .await
        .ok_or_else(|| RequestError::User {
            source: UserRequestError::SomethingNotFound,
        })?;
    if post_thread_is_full || event_is_full {
        if let Some(response) =
            redirect_to_canonical(&original_uri, replies_url(post_thread_id, event_id))
        {
            return Ok(response);
        }
    }

    // AJAX path: return the fragment
    if is_ajax {
        return Ok(Maud(
            state
                .render_post_replies(post_thread_id, event_id, &session)
                .await?,
        )
        .into_response());
    }

    // No-JS path: render full page with parent post and replies
    let parent_post = client_ref.db().get_social_post(event_id).await;

    let (comments, _) = client_ref
        .db()
        .paginate_social_post_comments_rev(event_id, None, 100)
        .await;

    let body = html! {
        // Show the parent post
        @if let Some(ref parent) = parent_post {
            div ."o-mainBarTimeline__item" {
                (state.render_post_context(
                    &client_ref,
                    parent.author
                    ).event_id(parent.event_id)
                    .post_thread_id(post_thread_id)
                    .maybe_content(parent.content.djot_content.as_deref())
                    .timestamp(parent.ts)
                    .ro(state.ro_mode(&session))
                    .call().await?)
            }
        }

        // Show replies
        @for comment in &comments {
            @if let Some(djot_content) = comment.content.djot_content.as_ref() {
                div ."o-mainBarTimeline__item" style="margin-left: 1rem;" {
                    (state.render_post_context(
                        &client_ref,
                        comment.author
                        ).event_id(comment.event_id)
                        .post_thread_id(post_thread_id)
                        .content(djot_content)
                        .reply_count(comment.reply_count)
                        .timestamp(comment.ts)
                        .ro(state.ro_mode(&session))
                        .call().await?)
                }
            }
        }
    };

    Ok(Maud(
        state
            .render_nojs_full_page(&session, "Replies", body)
            .await?,
    )
    .into_response())
}

#[bon::bon]
impl UiState {
    #[builder]
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn timeline_common_navbar(
        &self,
        session: &UserSession,
        /// Active timeline destination, if any.
        active: Option<fragment::Destination>,
        /// Unread counts for the destination list.
        #[builder(default)]
        counts: PendingCounts,
        /// Whether the destination badges should update over the updates socket.
        #[builder(default)]
        live: bool,
        /// Atom feed for the current profile, if any.
        feed_url: Option<&str>,
        /// If true, the new post form is hidden (e.g., on shoutbox page which
        /// has its own input)
        #[builder(default)]
        hide_new_post_form: bool,
        /// If true, show the news post form in place of the regular post form.
        #[builder(default)]
        show_news_post_form: bool,
        /// If true, render the regular post form inside a collapsed disclosure.
        #[builder(default)]
        collapse_new_post_form: bool,
    ) -> RequestResult<Markup> {
        let client = self.client(session.id()).await?;
        let client_ref = client.client_ref()?;
        let user_id = client_ref.rostra_id();

        let ro_mode = self.ro_mode(session);
        // The signed-in identity is shown next to the composer instead of in
        // the navigation column, so it stays out of the way while browsing.
        let posting_as = if show_news_post_form || !hide_new_post_form {
            Some(self.render_self_profile_summary(session).await?)
        } else {
            None
        };
        Ok(crate::layout::render_app_navbar(
            None,
            html! {
                (fragment::timeline_destination_group(active, counts, live, feed_url))

                @if show_news_post_form {
                    (Self::news_post_form_disclosure(
                        ro_mode,
                        Some(user_id),
                        posting_as.clone(),
                    ))
                } @else if !hide_new_post_form {
                    @if collapse_new_post_form {
                        (Self::new_post_form_disclosure(
                            ro_mode,
                            Some(user_id),
                            posting_as.clone(),
                        ))
                    } @else {
                        (self.new_post_form(None, ro_mode, Some(user_id), posting_as.clone()))
                    }
                }
            },
        ))
    }

    async fn handle_get_updates(
        &self,
        mut ws: WebSocket,
        user: &UserSession,
        initial_pending: PendingCounts,
        on_shoutbox: bool,
    ) -> RequestResult<()> {
        let client = self.client(user.id()).await?;
        let client_ref = client.client_ref()?;
        let self_id = client_ref.rostra_id();
        let mut new_posts = client_ref.new_posts_subscribe();
        let mut new_shoutbox = client_ref.new_shoutbox_subscribe();
        let mut dm_progress = client_ref.db().dm_progress_subscribe();

        // Register before the initial catch-up wakeup so arrivals during page
        // rendering or websocket setup cannot fall between the two.
        let message_wakeup = html! { div x-init="$dispatch('messages:changed')" {} };
        if self
            .id_secret(user.session_token())
            .is_some_and(|secret| client_ref.require_dm_authority(secret).is_ok())
            && ws
                .send(message_wakeup.clone().into_string().into())
                .await
                .is_err()
        {
            return Ok(());
        }

        let followees: HashMap<RostraId, PersonasTagsSelector> = client_ref
            .db()
            .get_followees(self_id)
            .await
            .into_iter()
            .collect();

        let mut followees_count = initial_pending.followees as u64;
        let mut network_count = initial_pending.network as u64;
        let mut notifications_count = initial_pending.notifications as u64;
        let mut shoutbox_count = initial_pending.shoutbox as u64;
        let mut messages_count = initial_pending.messages as u64;
        let mut message_badge_refresh = tokio::time::interval(Duration::from_secs(2));
        message_badge_refresh.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

        loop {
            let mut messages_changed = false;
            tokio::select! {
                result = dm_progress.changed() => {
                    if result.is_err() { break; }
                    messages_changed = true;
                }
                result = new_posts.recv() => {
                    let (event_content, social_post) = match result {
                        Ok(event_content) => event_content,
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                            break;
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                            continue;
                        }
                    };
                    if event_content.event.event.kind != EventKind::SOCIAL_POST {
                        continue;
                    }
                    let author = event_content.event.event.author;
                    if author == self_id {
                        continue;
                    }

                    network_count += 1;

                    if followees
                        .get(&author)
                        .is_some_and(|selector| {
                            let tags = social_post.persona_tags();
                            if tags.is_empty() {
                                return true;
                            }
                            selector.matches_tags(&tags)
                        })
                    {
                        followees_count += 1;
                    }

                    let is_reply_to_self =
                        social_post.reply_to.map(|ext_id| ext_id.rostra_id()) == Some(self_id);
                    let is_self_mention = client_ref
                        .db()
                        .is_self_mention(event_content.event.event_id.to_short())
                        .await;
                    if is_reply_to_self || is_self_mention {
                        notifications_count += 1;
                    }
                }
                result = new_shoutbox.recv() => {
                    let (event_content, shoutbox_content) = match result {
                        Ok(event_content) => event_content,
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                            break;
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                            continue;
                        }
                    };
                    let author = event_content.event.event.author;

                    // Only count shoutbox posts if not on shoutbox page
                    if !on_shoutbox && author != self_id {
                        shoutbox_count += 1;
                    }

                    // Send the rendered shout for live updates (only if on shoutbox page)
                    if on_shoutbox {
                        let shout_html = self
                            .render_shoutbox_post_live(&client_ref, self_id, author, &shoutbox_content)
                            .await
                            .into_string();
                        if ws.send(shout_html.into()).await.is_err() {
                            break;
                        }
                    }
                }
                _ = message_badge_refresh.tick() => {
                    messages_count = super::messages::unread_count(self, user).await as u64;
                }
            }

            if messages_changed
                && self
                    .id_secret(user.session_token())
                    .is_some_and(|secret| client_ref.require_dm_authority(secret).is_ok())
                && ws
                    .send(message_wakeup.clone().into_string().into())
                    .await
                    .is_err()
            {
                break;
            }

            let badge_html = self
                .render_tab_badges(
                    followees_count,
                    network_count,
                    notifications_count,
                    shoutbox_count,
                    messages_count,
                )
                .into_string();
            if ws.send(badge_html.into()).await.is_err() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        Ok(())
    }

    fn render_tab_badges(
        &self,
        followees: u64,
        network: u64,
        notifications: u64,
        shoutbox: u64,
        messages: u64,
    ) -> Markup {
        let dispatch = format!(
            "$dispatch('badges:updated', {{ followees: {followees}, network: {network}, notifications: {notifications}, shoutbox: {shoutbox}, messages: {messages} }})"
        );
        html! {
            div x-init=(dispatch) {}
        }
    }

    /// Render a shoutbox post for live WebSocket updates.
    /// Returns HTML that will be appended to #shoutbox-posts via x-merge.
    async fn render_shoutbox_post_live(
        &self,
        client: &ClientRef<'_>,
        self_id: RostraId,
        author: RostraId,
        content: &content_kind::Shoutbox,
    ) -> Markup {
        let profile = self.get_social_profile(author, client).await;
        let rendered_content = self
            .render_content(client, author, &content.djot_content)
            .await;

        // Get the actual latest cursor from the database
        let latest_cursor = client.db().get_latest_shoutbox_received_at_cursor().await;

        // Cookie name and value for updating "last seen" when on shoutbox page
        let cookie_name = format!("{}-shoutbox-last-seen", self_id.to_short());
        let cookie_value = latest_cursor
            .map(|c| format!(r#"{{"ts":{},"seq":{}}}"#, u64::from(c.ts), c.seq))
            .unwrap_or_default();

        // WebSocket handler supports x-merge="append" for appending children to
        // target
        html! {
            div id="shoutbox-posts" x-merge="append" {
                div ."o-shoutbox__post -new"
                    x-autofocus
                    x-init=(format!(r#"document.cookie = '{cookie_name}=' + encodeURIComponent('{cookie_value}') + '; path=/; max-age=31536000';"#))
                {
                    (fragment::avatar("o-shoutbox__avatar", self.avatar_url(author, profile.event_id), "Avatar"))
                    div ."o-shoutbox__postBody" {
                        div ."o-shoutbox__postMeta" {
                            a ."o-shoutbox__author" href=(profile_url(author)) {
                                (profile.display_name)
                            }
                            span ."o-shoutbox__timestamp" { "just now" }
                        }
                        div ."o-shoutbox__postContent" {
                            (rendered_content)
                        }
                    }
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn render_timeline_page(
        &self,
        navbar: TimelineNavbar,
        pagination: Option<TimelineCursor>,
        session: &UserSession,
        cookies: &mut Cookies,
        mode: TimelineMode,
        is_ajax_request: bool,
        og: Option<&OpenGraphMeta>,
        json_ld: Option<&str>,
    ) -> RequestResult<Markup> {
        self.render_timeline_page_with_tab(
            navbar,
            pagination,
            session,
            cookies,
            mode,
            is_ajax_request,
            og,
            json_ld,
            TimelineViewTab::Posts,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn render_timeline_page_with_tab(
        &self,
        navbar: TimelineNavbar,
        pagination: Option<TimelineCursor>,
        session: &UserSession,
        cookies: &mut Cookies,
        mode: TimelineMode,
        is_ajax_request: bool,
        og: Option<&OpenGraphMeta>,
        json_ld: Option<&str>,
        view_tab: TimelineViewTab,
    ) -> RequestResult<Markup> {
        let client = self.client(session.id()).await?;
        let client_ref = client.client_ref()?;
        let (pending_counts, debug_info) = self
            .handle_notification_cookies(&client_ref, pagination.is_some(), cookies, mode)
            .await?;
        let pending_counts = PendingCounts {
            messages: super::messages::unread_count(self, session).await,
            ..pending_counts
        };

        let timeline = self
            .render_main_bar_timeline(session, mode)
            .maybe_pagination(pagination)
            .pending_counts(pending_counts)
            .debug_info(debug_info)
            .view_tab(view_tab)
            .call()
            .await?;

        if is_ajax_request {
            return Ok(timeline);
        }

        let navbar = match navbar {
            TimelineNavbar::SelfTimeline {
                hide_new_post_form,
                show_news_post_form,
            } => {
                self.timeline_common_navbar()
                    .session(session)
                    .maybe_active(mode.active(client_ref.rostra_id()))
                    .counts(pending_counts)
                    .live(true)
                    .hide_new_post_form(hide_new_post_form)
                    .show_news_post_form(show_news_post_form)
                    .collapse_new_post_form(matches!(
                        mode,
                        TimelineMode::Followees
                            | TimelineMode::Mutual
                            | TimelineMode::FollowPower2
                            | TimelineMode::Network
                    ))
                    .call()
                    .await?
            }
            TimelineNavbar::Profile(profile_id) => {
                let feed_url = match mode {
                    TimelineMode::ProfileReplies(_) => None,
                    _ => Some(profile_feed_url(profile_id)),
                };
                self.render_navbar(
                    profile_id,
                    session,
                    mode.active(client_ref.rostra_id()),
                    pending_counts,
                    true,
                    feed_url.as_deref(),
                )
                .await?
            }
        };

        // Otherwise return the full page
        let page_layout = self.render_page_layout(navbar, timeline);

        let content = html! {
            (page_layout)

            // Dialog containers for timeline interactions
            (crate::layout::render_post_image_dialog())
            div id="post-preview-dialog" ."o-previewDialog" x-sync {}
            div id="media-list" ."o-mediaList" x-sync {}
            div id="ajax-scripts" style="display: none;" {}
            div id="follow-dialog-content" {}

            // Initialize emoji picker and make Database available globally
            script type="module" src="/assets/emoji-init.js" {}


            (re_typeset())

        };

        // Build feed links for profile pages
        let feed_links = match mode {
            TimelineMode::Profile(profile_id) | TimelineMode::ProfilePosts(profile_id) => {
                let profile = self.get_social_profile(profile_id, &client_ref).await;
                Some(FeedLinks {
                    title: format!("{} - Rostra Feed", profile.display_name),
                    atom_url: profile_feed_url(profile_id),
                })
            }
            _ => None,
        };

        self.render_html_page(
            "Rostra",
            content,
            feed_links.as_ref(),
            og,
            json_ld,
            og.is_none(),
        )
        .await
    }

    pub(crate) async fn handle_notification_cookies(
        &self,
        client: &ClientRef<'_>,
        is_paginated: bool,
        cookies: &mut Cookies,
        mode: TimelineMode,
    ) -> RequestResult<(PendingCounts, super::debug::NotificationDebugInfo)> {
        use super::debug::NotificationDebugInfo;

        // If this is a non-first page, we don't need to do anything
        if is_paginated {
            return Ok((PendingCounts::default(), NotificationDebugInfo::default()));
        }

        match mode {
            TimelineMode::Profile(_)
            | TimelineMode::ProfilePosts(_)
            | TimelineMode::ProfileReplies(_)
            | TimelineMode::News => {
                Ok((PendingCounts::default(), NotificationDebugInfo::default()))
            }
            TimelineMode::Followees
            | TimelineMode::Mutual
            | TimelineMode::FollowPower2
            | TimelineMode::Network
            | TimelineMode::Notifications => {
                let rostra_id = client.rostra_id();
                let latest_cursor = client
                    .db()
                    .get_latest_social_post_received_at_cursor()
                    .await;

                // Save the cursor for the current tab
                if let Some(cursor) = latest_cursor {
                    match mode {
                        TimelineMode::Followees => {
                            cookies.save_followees_last_seen(rostra_id, cursor)
                        }
                        TimelineMode::Mutual => {} // do not advance Following's last-seen
                        TimelineMode::Network => cookies.save_network_last_seen(rostra_id, cursor),
                        TimelineMode::Notifications => {
                            cookies.save_notifications_last_seen(rostra_id, cursor)
                        }
                        _ => {}
                    }
                }

                // Count pending for all tabs (except the current one which is
                // now 0)
                let pending = self.count_pending_for_tabs(client, cookies, mode).await;

                Ok((
                    pending,
                    NotificationDebugInfo::for_save(mode, latest_cursor),
                ))
            }
        }
    }

    async fn count_pending_for_tabs(
        &self,
        client: &ClientRef<'_>,
        cookies: &Cookies,
        current_mode: TimelineMode,
    ) -> PendingCounts {
        let rostra_id = client.rostra_id();

        let followees_count = if current_mode == TimelineMode::Followees {
            0
        } else {
            self.count_pending_for_tab(
                client,
                cookies.get_followees_last_seen(rostra_id),
                TimelineMode::Followees,
            )
            .await
        };

        let network_count = if current_mode == TimelineMode::Network {
            0
        } else {
            self.count_pending_for_tab(
                client,
                cookies.get_network_last_seen(rostra_id),
                TimelineMode::Network,
            )
            .await
        };

        let notifications_count = if current_mode == TimelineMode::Notifications {
            0
        } else {
            self.count_pending_for_tab(
                client,
                cookies.get_notifications_last_seen(rostra_id),
                TimelineMode::Notifications,
            )
            .await
        };

        // Count pending shoutbox posts
        let shoutbox_count = client
            .db()
            .count_shoutbox_posts_since(cookies.get_shoutbox_last_seen(rostra_id), 10)
            .await;

        PendingCounts {
            followees: followees_count,
            network: network_count,
            notifications: notifications_count,
            shoutbox: shoutbox_count,
            messages: 0,
        }
    }

    async fn count_pending_for_tab(
        &self,
        client: &ClientRef<'_>,
        cookie_cursor: Option<ReceivedAtPaginationCursor>,
        mode: TimelineMode,
    ) -> usize {
        let start_cursor = cookie_cursor.map(|c| c.next());
        let (posts, _) = client
            .db()
            .paginate_social_posts_by_received_at(start_cursor, 10, mode.to_filter_fn(client).await)
            .await;
        posts.len()
    }

    pub async fn render_post_replies(
        &self,
        post_thread_id: ShortEventId,
        post_id: ShortEventId,
        session: &UserSession,
    ) -> RequestResult<Markup> {
        let client = self.client(session.id()).await?;
        let client_ref = client.client_ref()?;

        // Note: we actually are not doing any pagination
        let (comments, _) = self
            .client(session.id())
            .await?
            .db()?
            .paginate_social_post_comments_rev(post_id, None, 100)
            .await;

        Ok(html! {
            // Replies container with placeholders inside
            div ."m-postView__replies"
                id=(super::post::post_replies_html_id(post_thread_id, post_id))
            {
                // Placeholders for inline reply (form, preview, added)
                div id=(super::post::post_inline_reply_form_html_id(post_thread_id, post_id)) {}
                div id=(super::post::post_inline_reply_preview_html_id(post_thread_id, post_id)) {}
                div id=(super::post::post_inline_reply_added_html_id(post_thread_id, post_id)) x-merge="after" {}

                // Existing replies
                @for comment in comments {
                    @if let Some(djot_content) = comment.content.djot_content.as_ref() {
                        div ."o-postOverview__repliesItem" {
                            (self.render_post_context(
                                &client_ref,
                                comment.author
                                ).event_id(comment.event_id)
                                .post_thread_id(post_thread_id)
                                .content(djot_content)
                                .reply_count(comment.reply_count)
                                .timestamp(comment.ts)
                                .ro(self.ro_mode(session))
                                .call().await?)
                        }
                    }
                }

                (re_typeset())
            }
        })
    }

    async fn follow_about_data(
        &self,
        session: &UserSession,
        client_ref: &ClientRef<'_>,
        mode: TimelineMode,
        render_list: bool,
    ) -> RequestResult<Option<(&'static str, usize, Option<Markup>)>> {
        let self_id = client_ref.rostra_id();
        let (about_label, empty_msg, note, entries) = match mode {
            TimelineMode::Followees => {
                let entries = client_ref
                    .db()
                    .get_followees(self_id)
                    .await
                    .into_iter()
                    .map(|(id, sel)| (id, super::settings::FollowListEntry::Following(sel)))
                    .collect::<Vec<_>>();
                (
                    "About Following",
                    "You are not following anyone yet.",
                    None,
                    entries,
                )
            }
            TimelineMode::Mutual => {
                let followers: HashSet<RostraId> =
                    client_ref.db().get_followers(self_id).await.into_iter().collect();
                let entries = client_ref
                    .db()
                    .get_followees(self_id)
                    .await
                    .into_iter()
                    .filter(|(id, _)| followers.contains(id))
                    .map(|(id, sel)| (id, super::settings::FollowListEntry::Following(sel)))
                    .collect::<Vec<_>>();
                ("About mutual Follows", "No mutual follows yet.", None, entries)
            }
            TimelineMode::FollowPower2 => {
                let (_followees, extended) = client_ref.db().get_followees_extended(self_id).await;
                let entries = extended
                    .into_iter()
                    .map(|id| (id, super::settings::FollowListEntry::NotFollowing))
                    .collect::<Vec<_>>();
                (
                    "About Follow²",
                    "No 2nd degree follows yet.",
                    Some("Showing only 2nd degree follows."),
                    entries,
                )
            }
            _ => return Ok(None),
        };

        let count = entries.len();
        let body = if render_list {
            let list = self
                .render_follow_people_list(session, entries, None, empty_msg)
                .await?;
            Some(html! {
                div ."o-mainBarTimeline__aboutBody" {
                    div ."o-mainBarTimeline__aboutHeader" {
                        span ."o-mainBarTimeline__aboutCount" {
                            (count)
                            (if count == 1 { " person" } else { " people" })
                        }
                        @if let Some(note) = note {
                            p ."o-mainBarTimeline__aboutNote" { (note) }
                        }
                    }
                    (list)
                }
            })
        } else {
            None
        };

        Ok(Some((about_label, count, body)))
    }

    async fn profile_follow_data(
        &self,
        session: &UserSession,
        client_ref: &ClientRef<'_>,
        profile_id: RostraId,
        view_tab: TimelineViewTab,
    ) -> RequestResult<Option<Markup>> {
        let followers = client_ref.db().get_followers(profile_id).await;
        let followees = client_ref.db().get_followees(profile_id).await;
        let followers_count = followers.len();
        let following_count = followees.len();

        let ids: Vec<RostraId> = match view_tab {
            TimelineViewTab::Followers => followers,
            TimelineViewTab::Following => followees.into_iter().map(|(id, _)| id).collect(),
            _ => return Ok(None),
        };
        let viewer_followees: HashMap<RostraId, PersonasTagsSelector> = client_ref
            .db()
            .get_followees(session.id())
            .await
            .into_iter()
            .collect();
        let entries = ids
            .into_iter()
            .map(|id| {
                let entry = match viewer_followees.get(&id) {
                    Some(sel) => super::settings::FollowListEntry::Following(sel.clone()),
                    None => super::settings::FollowListEntry::NotFollowing,
                };
                (id, entry)
            })
            .collect();
        let empty_msg = if view_tab == TimelineViewTab::Followers {
            "No followers yet."
        } else {
            "Not following anyone yet."
        };
        let list = self
            .render_follow_people_list(session, entries, None, empty_msg)
            .await?;
        Ok(Some(html! {
            div ."o-mainBarTimeline__headerTabs" {
                a ."o-mainBarTimeline__headerTab"
                    ."-active"[view_tab == TimelineViewTab::Followers]
                    href=(profile_followers_url(profile_id))
                    aria-current=[(view_tab == TimelineViewTab::Followers).then_some("page")]
                {
                    span ."o-mainBarTimeline__headerTabLabel" { "Followers" }
                    span ."o-mainBarTimeline__headerTabCount" { (followers_count) }
                }
                a ."o-mainBarTimeline__headerTab"
                    ."-active"[view_tab == TimelineViewTab::Following]
                    href=(profile_following_url(profile_id))
                    aria-current=[(view_tab == TimelineViewTab::Following).then_some("page")]
                {
                    span ."o-mainBarTimeline__headerTabLabel" { "Following" }
                    span ."o-mainBarTimeline__headerTabCount" { (following_count) }
                }
            }
            div ."o-mainBarTimeline__aboutBody" {
                (list)
            }
        }))
    }

    #[builder]
    pub(crate) async fn render_main_bar_timeline(
        &self,
        #[builder(start_fn)] session: &UserSession,
        #[builder(start_fn)] mode: TimelineMode,
        pagination: Option<TimelineCursor>,
        pending_counts: PendingCounts,
        debug_info: Option<super::debug::NotificationDebugInfo>,
        #[builder(default)] view_tab: TimelineViewTab,
    ) -> RequestResult<Markup> {
        let debug_info = debug_info.unwrap_or_default();
        let client = self.client(session.id()).await?;
        let client_ref = client.client_ref()?;
        let self_id = client_ref.rostra_id();

        let show_about = view_tab == TimelineViewTab::About;
        let about_data = self
            .follow_about_data(session, &client_ref, mode, show_about)
            .await?;

        let profile_header = if let Some(profile_id) = mode.profile_id() {
            let summary = self
                .render_profile_summary(profile_id, session, self.ro_mode(session), true)
                .await?;
            let follow_body = self
                .profile_follow_data(session, &client_ref, profile_id, view_tab)
                .await?;
            Some((summary, follow_body))
        } else {
            None
        };

        let show_list = about_data.as_ref().is_some_and(|(_, _, b)| b.is_some())
            || profile_header.as_ref().is_some_and(|(_, b)| b.is_some());

        let (filtered_posts, cursor) = if show_list {
            (Vec::new(), None)
        } else {
            mode.get_posts(&client_ref, pagination).await
        };

        let parents = if show_list {
            HashMap::new()
        } else {
            self.client(session.id())
                .await?
                .db()?
                .get_posts_by_id(
                    filtered_posts
                        .iter()
                        .flat_map(|post| post.reply_to.map(|ext_id| ext_id.event_id().to_short())),
                )
                .await
        };

        // Persona tags are embedded in post content, no batch lookup needed.
        // We just pass them through directly to the render functions.

        let ws_url = format!(
            "websocket('/updates?followees={f}&network={n}&notifications={no}&shoutbox={s}&messages={m}')",
            f = pending_counts.followees,
            n = pending_counts.network,
            no = pending_counts.notifications,
            s = pending_counts.shoutbox,
            m = pending_counts.messages
        );

        let list_body = about_data
            .as_ref()
            .and_then(|(_, _, b)| b.clone())
            .or_else(|| profile_header.as_ref().and_then(|(_, b)| b.clone()));

        Ok(html! {
            div ."o-mainBarTimeline"
                x-data=(ws_url)
            {
                @if let Some((about_label, count, _)) = &about_data {
                    div ."o-mainBarTimeline__headerTabs" {
                        a ."o-mainBarTimeline__headerTab"
                            ."-active"[!show_about]
                            href=(mode.to_path())
                            aria-current=[(!show_about).then_some("page")]
                        {
                            (mode.label())
                        }
                        a ."o-mainBarTimeline__headerTab"
                            ."-about"
                            ."-active"[show_about]
                            href=(format!("{}?tab=about", mode.to_path()))
                            aria-current=[show_about.then_some("page")]
                        {
                            span ."o-mainBarTimeline__headerTabLabel" { (about_label) }
                            span ."o-mainBarTimeline__headerTabCount" { (count) }
                        }
                    }
                } @else if let Some((summary, _)) = &profile_header {
                    div ."o-mainBarTimeline__profileHeader" {
                        (summary)
                    }
                } @else {
                    h1 ."o-mainBarTimeline__pageTitle" { (mode.label()) }
                }
                @if let Some(section_tabs) = follow_section_tabs(mode) {
                    (section_tabs)
                }
                @if let Some(section_tabs) = self_profile_section_tabs(mode, self_id) {
                    (section_tabs)
                }
                // DEBUG: notification counting info (enable with ROSTRA_DEBUG_NOTIFICATIONS=1)
                (debug_info.render())
                @if let Some(body) = list_body {
                    (body)
                } @else {
                div ."o-mainBarTimeline__switches" {

                    label ."o-mainBarTimeline__repliesLabel" for="show-replies" { "Replies" }
                    label ."o-mainBarTimeline__repliesToggle switch" {
                        input id="show-replies"
                        ."o-mainBarTimeline__showReplies"
                        type="checkbox" checked
                            onclick="this.closest('.o-mainBarTimeline').classList.toggle('-hideReplies', !this.checked)"
                        { }
                        span class="slider round" { }
                    }
                }
                div id="new-post-preview" ."o-mainBarTimeline__item -preview -empty" x-sync { }
                div id="new-post-added" x-merge="after" {}
                div id="timeline-posts" x-merge="append" {
                    @for post in &filtered_posts {
                        @if let Some(djot_content) = post.content.djot_content.as_ref() {
                            @let effective_tags = post.content.persona_tags();
                            @let post_id = ExternalEventId::new(post.author, post.event_id);
                            @let extra_buttons = if post.content.news {
                                Some(self.render_news_vote_controls(
                                    post_id,
                                    client_ref.db().get_social_vote_sum(post_id).await,
                                    client_ref.get_self_social_vote(post_id).await.flatten(),
                                    self.ro_mode(session),
                                ))
                            } else {
                                None
                            };
                            div ."o-mainBarTimeline__item"
                            ."-reply"[post.reply_to.is_some()]
                            ."-post"[post.reply_to.is_none()]
                            {
                                (
                                    self.render_post_context(
                                        &client_ref,
                                        post.author,
                                    ).persona_tags(&effective_tags)
                                    .maybe_reply_to(
                                        post.reply_to
                                            .map(|reply_to| (
                                                reply_to.rostra_id(),
                                                reply_to.event_id(),
                                                parents.get(&reply_to.event_id().to_short()))
                                            )
                                        )
                                        .event_id(post.event_id)
                                        .post_thread_id(post.event_id)
                                        .content(djot_content)
                                        .maybe_url(post.content.url.as_ref())
                                        .maybe_title(post.content.title.as_deref())
                                        .reply_count(post.reply_count)
                                        .timestamp(post.ts)
                                        .maybe_extra_buttons(extra_buttons)
                                        .ro(self.ro_mode(session))
                                        .call()
                                        .await?
                                )
                            }
                        }
                    }
                }
                @if let Some(cursor) = cursor {
                    // Infinite scroll: load more posts when approaching bottom
                    // See: https://stackoverflow.com/q/58622664/134409
                    // for why plain `x-intersect` can't be used.
                    @let href = format!("{}?{}", mode.to_path(), cursor.to_query_params());
                    a
                        id="load-more-posts" ."o-mainBarTimeline__rest -empty"
                        "href"=(href)
                        x-init="new IntersectionObserver((entries, obs) => { if (entries[0].isIntersecting) { obs.disconnect(); $ajax($el.href, { targets: ['load-more-posts', 'timeline-posts'] }); } }, { root: document.body, rootMargin: '0px 0px 250% 0px' }).observe($el)"
                    { "More posts" }
                } @else {
                    div id="load-more-posts" ."o-mainBarTimeline__rest -empty" {}
                }
                }
            }
        })
    }

    pub(crate) fn render_news_vote_controls(
        &self,
        post_id: ExternalEventId,
        vote_sum: i64,
        self_vote: Option<bool>,
        ro: RoMode,
    ) -> Markup {
        let controls_id = news_vote_controls_html_id(post_id);
        let up_vote_value = if self_vote == Some(true) {
            "clear"
        } else {
            "up"
        };
        let down_vote_value = if self_vote == Some(false) {
            "clear"
        } else {
            "down"
        };

        html! {
            div #(controls_id) ."m-newsVote" {
                form action="/news/vote" method="post" x-target=(controls_id) {
                    input type="hidden" name="post_id" value=(post_id) {}
                    button
                        ."m-newsVote__button u-button"
                        ."-active"[self_vote == Some(true)]
                        type="submit"
                        name="vote"
                        value=(up_vote_value)
                        title="Upvote"
                        aria-label="Upvote"
                        disabled[ro.to_disabled()]
                    { "👍" }
                }
                span ."m-newsVote__score" title="News score" { (vote_sum) }
                form action="/news/vote" method="post" x-target=(controls_id) {
                    input type="hidden" name="post_id" value=(post_id) {}
                    button
                        ."m-newsVote__button u-button"
                        ."-active"[self_vote == Some(false)]
                        type="submit"
                        name="vote"
                        value=(down_vote_value)
                        title="Downvote"
                        aria-label="Downvote"
                        disabled[ro.to_disabled()]
                    { "👎" }
                }
            }
        }
    }

    pub(crate) fn render_user_handle(
        &self,
        _event_id: Option<ShortEventId>,
        id: RostraId,
        profile: Option<&IdSocialProfileRecord>,
    ) -> Markup {
        // TODO: I wanted this to be some kind of a popover etc. but looks
        // like `anchored` css is not there yet
        let display_name = if let Some(profile) = profile {
            profile.display_name.clone()
        } else {
            id.to_short().to_string()
        };
        html! {
            div
                ."a-userNameHandle"
            {
                a
                    ."a-userNameHandle__displayName u-displayName"
                    href=(crate::routes::url::profile_url(id))
                {
                    (display_name)
                }
            }
        }
    }
}

/// Unified cursor for timeline pagination that can hold either event-time or
/// received-time cursors.
///
/// - `EventTime`: For Followees/Network/Profile tabs - ordered by author's
///   timestamp
/// - `ReceivedTime`: For Notifications tab - ordered by when we received the
///   post
#[derive(Copy, Clone, Debug)]
pub(crate) enum TimelineCursor {
    EventTime(EventPaginationCursor),
    ReceivedTime(ReceivedAtPaginationCursor),
    NewsRank(NewsRankPaginationCursor),
}

impl TimelineCursor {
    /// Build query parameters for the "load more" URL
    fn to_query_params(self) -> String {
        match self {
            TimelineCursor::EventTime(c) => {
                format!("ts={}&event_id={}", c.ts, c.event_id)
            }
            TimelineCursor::ReceivedTime(c) => {
                format!("ts={}&seq={}", c.ts, c.seq)
            }
            TimelineCursor::NewsRank(c) => {
                format!("score={}&post_id={}", c.score, c.post_id)
            }
        }
    }
}

/// Sibling-view slider for the Following feeds.
fn follow_section_tabs(mode: TimelineMode) -> Option<Markup> {
    let active = match mode {
        TimelineMode::Followees => 0,
        TimelineMode::Mutual => 1,
        TimelineMode::FollowPower2 => 2,
        _ => return None,
    };
    Some(fragment::section_tabs(
        "Following views",
        &[
            fragment::SectionTab {
                label: "All",
                href: "/following",
                active: active == 0,
            },
            fragment::SectionTab {
                label: "Mutual",
                href: "/following/mutual",
                active: active == 1,
            },
            fragment::SectionTab {
                label: "Follow²",
                href: "/following/power-2",
                active: active == 2,
            },
        ],
    ))
}

/// Sibling-view slider for the viewer's own profile.
fn self_profile_section_tabs(mode: TimelineMode, self_id: RostraId) -> Option<Markup> {
    let profile_id = match mode {
        TimelineMode::Profile(id)
        | TimelineMode::ProfilePosts(id)
        | TimelineMode::ProfileReplies(id)
            if id == self_id =>
        {
            id
        }
        _ => return None,
    };
    let timeline = profile_url(profile_id);
    let posts = profile_posts_url(profile_id);
    let replies = profile_replies_url(profile_id);
    Some(fragment::section_tabs(
        "Profile views",
        &[
            fragment::SectionTab {
                label: "Timeline",
                href: &timeline,
                active: matches!(mode, TimelineMode::Profile(_)),
            },
            fragment::SectionTab {
                label: "Posts",
                href: &posts,
                active: matches!(mode, TimelineMode::ProfilePosts(_)),
            },
            fragment::SectionTab {
                label: "Replies",
                href: &replies,
                active: matches!(mode, TimelineMode::ProfileReplies(_)),
            },
        ],
    ))
}

#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) enum TimelineMode {
    Followees,
    Mutual,
    FollowPower2,
    Network,
    News,
    Notifications,
    Profile(RostraId),
    ProfilePosts(RostraId),
    ProfileReplies(RostraId),
}

impl TimelineMode {
    fn profile_id(self) -> Option<RostraId> {
        match self {
            TimelineMode::Profile(id)
            | TimelineMode::ProfilePosts(id)
            | TimelineMode::ProfileReplies(id) => Some(id),
            _ => None,
        }
    }

    fn to_path(self) -> String {
        match self {
            TimelineMode::Followees => "/following".to_string(),
            TimelineMode::Mutual => "/following/mutual".to_string(),
            TimelineMode::FollowPower2 => "/following/power-2".to_string(),
            TimelineMode::Network => "/network".to_string(),
            TimelineMode::News => "/news".to_string(),
            TimelineMode::Notifications => "/notifications".to_string(),
            TimelineMode::Profile(rostra_id) => profile_url(rostra_id),
            TimelineMode::ProfilePosts(rostra_id) => profile_posts_url(rostra_id),
            TimelineMode::ProfileReplies(rostra_id) => profile_replies_url(rostra_id),
        }
    }

    fn active(&self, self_id: RostraId) -> Option<fragment::Destination> {
        match self {
            TimelineMode::Followees => Some(fragment::Destination::Following),
            TimelineMode::Mutual => Some(fragment::Destination::Mutual),
            TimelineMode::FollowPower2 => Some(fragment::Destination::FollowPower2),
            TimelineMode::Network => Some(fragment::Destination::Network),
            TimelineMode::News => Some(fragment::Destination::News),
            TimelineMode::Notifications => Some(fragment::Destination::Notifications),
            TimelineMode::Profile(id) => {
                (*id == self_id).then_some(fragment::Destination::MyTimeline)
            }
            TimelineMode::ProfilePosts(id) => {
                (*id == self_id).then_some(fragment::Destination::MyPosts)
            }
            TimelineMode::ProfileReplies(id) => {
                (*id == self_id).then_some(fragment::Destination::MyReplies)
            }
        }
    }

    fn label(&self) -> &'static str {
        match self {
            TimelineMode::Followees => "Following",
            TimelineMode::Mutual => "Mutual follow",
            TimelineMode::FollowPower2 => "Follow²",
            TimelineMode::Network => "Network",
            TimelineMode::News => "News",
            TimelineMode::Notifications => "Notifications",
            TimelineMode::Profile(_) => "My Timeline",
            TimelineMode::ProfilePosts(_) => "My posts",
            TimelineMode::ProfileReplies(_) => "My replies",
        }
    }

    async fn get_posts(
        self,
        client: &ClientRef<'_>,
        pagination: Option<TimelineCursor>,
    ) -> (Vec<SocialPostRecord<SocialPost>>, Option<TimelineCursor>) {
        let filter_fn = self.to_filter_fn(client).await;

        if matches!(self, Self::News) {
            let cursor = pagination.and_then(|c| match c {
                TimelineCursor::NewsRank(c) => Some(c),
                _ => None,
            });
            let (posts, next) = client
                .db()
                .paginate_news_posts_by_rank_rev(cursor, 20)
                .await;
            return (
                posts.into_iter().map(|record| record.post).collect(),
                next.map(TimelineCursor::NewsRank),
            );
        }

        // For Notifications, order by when we received posts rather than when
        // they were authored. This ensures new notifications appear at the top.
        if matches!(self, Self::Notifications) {
            let cursor = pagination.and_then(|c| match c {
                TimelineCursor::ReceivedTime(c) => Some(c),
                _ => None,
            });
            let (posts, next) = client
                .db()
                .paginate_social_posts_by_received_at_rev(cursor, 20, filter_fn)
                .await;
            (posts, next.map(TimelineCursor::ReceivedTime))
        } else {
            let cursor = pagination.and_then(|c| match c {
                TimelineCursor::EventTime(c) => Some(c),
                _ => None,
            });
            let (posts, next) = client
                .db()
                .paginate_social_posts_rev(cursor, 20, filter_fn)
                .await;
            (posts, next.map(TimelineCursor::EventTime))
        }
    }

    #[allow(clippy::type_complexity)]
    async fn to_filter_fn(
        self,
        client: &ClientRef<'_>,
    ) -> Box<dyn Fn(&SocialPostRecord<SocialPost>) -> bool + Send + Sync + 'static> {
        fn author_matches_followees(
            self_id: RostraId,
            followees: HashMap<RostraId, PersonasTagsSelector>,
        ) -> Box<dyn Fn(&SocialPostRecord<SocialPost>) -> bool + Send + Sync + 'static> {
            Box::new(move |post: &SocialPostRecord<SocialPost>| {
                post.author != self_id
                    && followees.get(&post.author).is_some_and(|selector| {
                        let tags = post.content.persona_tags();
                        if tags.is_empty() {
                            return true;
                        }
                        selector.matches_tags(&tags)
                    })
            })
        }

        let self_id = client.rostra_id();
        match self {
            TimelineMode::Followees => {
                let followees: HashMap<RostraId, PersonasTagsSelector> = client
                    .db()
                    .get_followees(self_id)
                    .await
                    .into_iter()
                    .collect();
                author_matches_followees(self_id, followees)
            }
            TimelineMode::Mutual => {
                let followers: HashSet<RostraId> = client
                    .db()
                    .get_followers(self_id)
                    .await
                    .into_iter()
                    .collect();
                let followees: HashMap<RostraId, PersonasTagsSelector> = client
                    .db()
                    .get_followees(self_id)
                    .await
                    .into_iter()
                    .filter(|(id, _)| followers.contains(id))
                    .collect();
                author_matches_followees(self_id, followees)
            }
            TimelineMode::FollowPower2 => {
                // Second-degree web of trust: my direct followees plus everyone
                // they follow. Direct followees keep their persona-tag filters
                // (same as Following); extended followees have no tag info, so
                // all of their posts are included.
                let (followees, extended) = client.db().get_followees_extended(self_id).await;
                Box::new(move |post: &SocialPostRecord<SocialPost>| {
                    if post.author == self_id {
                        return false;
                    }
                    if extended.contains(&post.author) {
                        return true;
                    }
                    followees.get(&post.author).is_some_and(|selector| {
                        let tags = post.content.persona_tags();
                        if tags.is_empty() {
                            return true;
                        }
                        selector.matches_tags(&tags)
                    })
                })
            }
            TimelineMode::Network => Box::new(
                // TODO: actually verify against extended followees
                move |post| post.author != self_id,
            ),
            TimelineMode::News => Box::new(|post| post.content.news),
            TimelineMode::Notifications => {
                let self_mentions = client.db().get_self_mentions().await;
                Box::new(move |post| {
                    post.author != self_id
                        && (post.reply_to.map(|ext_id| ext_id.rostra_id()) == Some(self_id)
                            || self_mentions.contains(&post.event_id))
                })
            }
            TimelineMode::Profile(rostra_id) => Box::new(move |post| post.author == rostra_id),
            TimelineMode::ProfilePosts(rostra_id) => {
                Box::new(move |post| post.author == rostra_id && post.reply_to.is_none())
            }
            TimelineMode::ProfileReplies(rostra_id) => {
                Box::new(move |post| post.author == rostra_id && post.reply_to.is_some())
            }
        }
    }
}
