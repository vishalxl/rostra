//! Reusable HTML fragments for the web UI.

#[cfg(test)]
mod tests;

use std::collections::BTreeSet;

use maud::{Markup, html};
use rostra_core::event::PersonaTag;

use super::timeline::PendingCounts;

/// A primary destination shown in the left navigation rail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Destination {
    MyTimeline,
    MyPosts,
    MyReplies,
    Following,
    Mutual,
    FollowPower2,
    Network,
    News,
    Notifications,
    Shoutbox,
    Messages,
}

impl Destination {
    /// Stable token used for CSS icon classes and the Alpine badge component.
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::MyTimeline => "my-timeline",
            Self::MyPosts => "my-posts",
            Self::MyReplies => "my-replies",
            Self::Following => "followees",
            Self::Mutual => "mutual",
            Self::FollowPower2 => "follow-power-2",
            Self::Network => "network",
            Self::News => "news",
            Self::Notifications => "notifications",
            Self::Shoutbox => "shoutbox",
            Self::Messages => "messages",
        }
    }

    pub(crate) fn path(self) -> &'static str {
        match self {
            Self::MyTimeline => "/my",
            Self::MyPosts => "/my/posts",
            Self::MyReplies => "/my/replies",
            Self::Following => "/following",
            Self::Mutual => "/following/mutual",
            Self::FollowPower2 => "/following/power-2",
            Self::Network => "/network",
            Self::News => "/news",
            Self::Notifications => "/notifications",
            Self::Shoutbox => "/shoutbox",
            Self::Messages => "/messages",
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::MyTimeline => "My Timeline",
            Self::MyPosts => "My posts",
            Self::MyReplies => "My replies",
            Self::Following => "Following",
            Self::Mutual => "Mutual follow",
            Self::FollowPower2 => "Follow²",
            Self::Network => "Network",
            Self::News => "News",
            Self::Notifications => "Notifications",
            Self::Shoutbox => "Shoutbox",
            Self::Messages => "Messages",
        }
    }

    /// Whether this destination can display an unread count.
    pub(crate) fn has_badge(self) -> bool {
        matches!(self, Self::Notifications | Self::Shoutbox | Self::Messages)
    }

    pub(crate) fn count(self, counts: &PendingCounts) -> usize {
        match self {
            Self::MyTimeline | Self::MyPosts | Self::MyReplies => 0,
            Self::Following => counts.followees,
            Self::Mutual => 0,
            Self::FollowPower2 => 0,
            Self::Network => counts.network,
            // News ranks posts rather than accumulating unread items.
            Self::News => 0,
            Self::Notifications => counts.notifications,
            Self::Shoutbox => counts.shoutbox,
            Self::Messages => counts.messages,
        }
    }

    /// Rendered as an indented sub-link of another destination.
    pub(crate) fn is_nested(self) -> bool {
        matches!(
            self,
            Self::Mutual | Self::MyPosts | Self::MyReplies | Self::FollowPower2
        )
    }

    /// Whether the row renders a count span at all.
    pub(crate) fn shows_count(self) -> bool {
        !matches!(
            self,
            Self::News
                | Self::Mutual
                | Self::MyTimeline
                | Self::MyPosts
                | Self::MyReplies
                | Self::FollowPower2
        )
    }
}

/// Dock the mobile tab bar at the top of the viewport instead of the bottom.
///
/// The stylesheet flips the bar position, the sheet direction, the safe-area
/// insets, and the page padding for the `-top` modifier, so this one constant
/// is all that needs to change to move the bar.
const MOBILE_TABS_DOCK_AT_TOP: bool = false;

/// Destinations pinned directly on the mobile tab bar. Everything else stays
/// reachable from the "More" sheet.
const MOBILE_TABS: [Destination; 4] = [
    Destination::Following,
    Destination::Network,
    Destination::Notifications,
    Destination::Messages,
];

/// A single link in the horizontal sibling-view slider.
pub(crate) struct SectionTab<'a> {
    pub(crate) label: &'a str,
    pub(crate) href: &'a str,
    pub(crate) active: bool,
}

/// Render a horizontally scrollable row of links for sibling views.
///
/// Every tab is an ordinary link, so the slider works without JavaScript and
/// degrades to a plain wrapping row when scrolling is unsupported.
pub(crate) fn section_tabs(aria_label: &str, tabs: &[SectionTab<'_>]) -> Markup {
    html! {
        nav ."o-sectionTabs" aria-label=(aria_label) {
            @for tab in tabs {
                a ."o-sectionTabs__item" ."-active"[tab.active]
                    href=(tab.href)
                    aria-current=[tab.active.then_some("page")]
                {
                    (tab.label)
                }
            }
        }
    }
}

/// Render the shared timeline destinations in the left navigation column.
///
/// A desktop list is always visible above the mobile breakpoint. Narrow
/// screens get a fixed icon tab bar plus a no-JavaScript "More" sheet, so the
/// reading column stays above the fold and badges stay visible.
///
/// Live callers supply counts for the surrounding `badgeCounts` Alpine
/// component. Private pages can use ordinary server counts without opening an
/// updates connection.
pub(crate) fn timeline_destination_group(
    active: Option<Destination>,
    counts: PendingCounts,
    live: bool,
    feed_url: Option<&str>,
) -> Markup {
    let badge_data = live.then(|| {
        format!(
            "badgeCounts({{ followees: {}, network: {}, notifications: {}, shoutbox: {}, messages: {} }})",
            counts.followees,
            counts.network,
            counts.notifications,
            counts.shoutbox,
            counts.messages
        )
    });
    html! {
        div ."o-appNavGroup"
            x-data=[badge_data.as_deref()]
            "@badges:updated.window"=[live.then_some("onUpdate($event.detail)")]
        {
            nav ."o-appNav" ."-desktop" aria-label="Timeline destinations" {
                h2 ."o-appNav__heading" { "Browse" }
                (timeline_destination_rows(active, counts, live, feed_url))
            }
            nav ."o-mobileTabs" ."-top"[MOBILE_TABS_DOCK_AT_TOP] aria-label="Primary" {
                @for destination in MOBILE_TABS {
                    (mobile_tab_row(destination, active, counts, live))
                }
                details ."o-mobileSheet" {
                    summary ."o-mobileTabs__item" ."-more"
                        ."-active"[mobile_more_active(active)]
                        title="More"
                    {
                        span ."o-appNav__icon" ."-more" aria-hidden="true" {}
                        span ."o-mobileTabs__label" { "More" }
                    }
                    div ."o-mobileSheet__panel" {
                        h2 ."o-mobileSheet__heading" { "Menu" }
                        nav ."o-appNav" ."-mobile" aria-label="Timeline destinations" {
                            (timeline_destination_rows(active, counts, live, feed_url))
                        }
                        div ."o-mobileSheet__utilities" {
                            (crate::layout::render_top_nav())
                        }
                    }
                }
            }
        }
    }
}

/// Whether a mobile tab should appear selected for the current destination.
/// Group parents stay selected while one of their nested views is active.
fn mobile_tab_active(destination: Destination, active: Option<Destination>) -> bool {
    match destination {
        Destination::Following => matches!(
            active,
            Some(Destination::Following | Destination::Mutual | Destination::FollowPower2)
        ),
        _ => active == Some(destination),
    }
}

/// Whether the "More" sheet contains the current destination.
fn mobile_more_active(active: Option<Destination>) -> bool {
    matches!(
        active,
        Some(
            Destination::MyTimeline
                | Destination::MyPosts
                | Destination::MyReplies
                | Destination::News
                | Destination::Shoutbox
        )
    )
}

/// Render one icon-only tab in the mobile bar.
fn mobile_tab_row(
    destination: Destination,
    active: Option<Destination>,
    counts: PendingCounts,
    live: bool,
) -> Markup {
    let key = destination.key();
    let label = destination.label();
    let count = destination.count(&counts);
    let has_badge = destination.has_badge();
    let is_active = mobile_tab_active(destination, active);
    html! {
        a ."o-mobileTabs__item"
            ."-active"[is_active]
            ."-pending"[count > 0 && has_badge]
            href=(destination.path())
            aria-current=[is_active.then_some("page")]
            title=(label)
            ":class"=[(live && has_badge).then(|| format!("{{ '-pending': {key} > 0 }}"))]
        {
            span ."o-appNav__icon" .(format!("-{key}")) aria-hidden="true" {}
            span ."o-mobileTabs__label" { (label) }
            @if has_badge {
                span ."o-mobileTabs__count"
                    x-text=[live.then(|| format!("formatCount({key})"))]
                {
                    @if count > 0 {
                        (count.min(99))
                        @if count >= 99 { "+" }
                    }
                }
            }
        }
    }
}

fn timeline_destination_rows(
    active: Option<Destination>,
    counts: PendingCounts,
    live: bool,
    feed_url: Option<&str>,
) -> Markup {
    html! {
        (destination_group_row(
            Destination::MyTimeline,
            &[Destination::MyPosts, Destination::MyReplies],
            active,
            counts,
            live,
        ))
        (destination_group_row(
            Destination::Following,
            &[Destination::Mutual, Destination::FollowPower2],
            active,
            counts,
            live,
        ))
        @for destination in [
            Destination::Network,
            Destination::News,
            Destination::Notifications,
            Destination::Shoutbox,
            Destination::Messages,
        ] {
            (destination_link_row(destination, active, counts, live))
        }
        @if let Some(url) = feed_url {
            a ."o-appNav__item" ."-feed" href=(url) title="Atom feed" aria-label="Atom feed" {
                span ."o-appNav__icon" ."-feed" aria-hidden="true" {}
                span ."o-appNav__label" { "Feed" }
            }
        }
    }
}

/// Render a single destination row. Nested rows are indented and omit counts.
fn destination_link_row(
    destination: Destination,
    active: Option<Destination>,
    counts: PendingCounts,
    live: bool,
) -> Markup {
    let key = destination.key();
    let label = destination.label();
    let count = destination.count(&counts);
    let has_badge = destination.has_badge();
    let is_active = active == Some(destination);
    html! {
        a ."o-appNav__item"
            ."-active"[is_active]
            ."-pending"[count > 0 && has_badge]
            ."-nested"[destination.is_nested()]
            href=(destination.path())
            aria-current=[is_active.then_some("page")]
            ":class"=[(live && has_badge).then(|| format!("{{ '-pending': {key} > 0 }}"))]
        {
            span ."o-appNav__icon" .(format!("-{key}")) aria-hidden="true" {}
            span ."o-appNav__label" { (label) }
            @if destination.shows_count() {
                span ."o-appNav__count"
                    x-text=[live.then(|| format!("formatCount({key})"))]
                {
                    @if count > 0 {
                        (count.min(99))
                        @if count >= 99 { "+" }
                    }
                }
            }
        }
    }
}

/// Render a destination that expands to reveal nested views via a right-aligned
/// downward-arrow toggle. The disclosure opens by default when one of its child
/// views is the active destination, so the active sub-tab stays visible.
fn destination_group_row(
    parent: Destination,
    children: &[Destination],
    active: Option<Destination>,
    counts: PendingCounts,
    live: bool,
) -> Markup {
    let key = parent.key();
    let label = parent.label();
    let count = parent.count(&counts);
    let has_badge = parent.has_badge();
    let is_active = active == Some(parent);
    let child_active = active.is_some_and(|active| children.contains(&active));
    let toggle_label = format!("Show {label} views");
    html! {
        div ."o-appNav__group" {
            a ."o-appNav__item"
                ."-active"[is_active]
                ."-pending"[count > 0 && has_badge]
                href=(parent.path())
                aria-current=[is_active.then_some("page")]
                ":class"=[(live && has_badge).then(|| format!("{{ '-pending': {key} > 0 }}"))]
            {
                span ."o-appNav__icon" .(format!("-{key}")) aria-hidden="true" {}
                span ."o-appNav__label" { (label) }
                @if parent.shows_count() {
                    span ."o-appNav__count"
                        x-text=[live.then(|| format!("formatCount({key})"))]
                    {
                        @if count > 0 {
                            (count.min(99))
                            @if count >= 99 { "+" }
                        }
                    }
                }
            }
            details ."o-appNav__subitems" open[child_active] {
                summary ."o-appNav__expandToggle"
                    title=(toggle_label.clone())
                    aria-label=(toggle_label)
                {
                    span ."o-appNav__expandIcon" aria-hidden="true" {}
                }
                div ."o-appNav__sublist" {
                    @for &child in children {
                        (destination_link_row(child, active, counts, live))
                    }
                }
            }
        }
    }
}

/// Render the shared mention and emoji autocomplete result list.
pub(crate) fn text_autocomplete(id: &str, upward: bool) -> Markup {
    let option_id = format!("'{id}-option-' + index");
    html! {
        div id=(id) ."m-textAutocomplete" ."-upward"[upward]
            role="listbox"
            x-show="showDropdown"
            x-cloak
            "@click.outside"="showDropdown = false"
        {
            template x-if="autocompleteType === 'mention'" {
                div {
                    template x-for="(result, index) in results" ":key"="result.rostra_id_reference" {
                        div ."m-textAutocomplete__item"
                            role="option"
                            ":id"=(option_id)
                            ":aria-selected"="index === selectedIndex"
                            ":class"="{ '-selected': index === selectedIndex }"
                            "@click"="selectResult(result)"
                        {
                            span ."m-textAutocomplete__displayName" x-text="result.display_name" {}
                            span ."m-textAutocomplete__id" x-text="'@' + result.rostra_id_reference.substring(0, 8)" {}
                        }
                    }
                }
            }
            template x-if="autocompleteType === 'emoji'" {
                div {
                    template x-for="(result, index) in results" ":key"="index" {
                        div ."m-textAutocomplete__item"
                            role="option"
                            ":id"=(option_id)
                            ":aria-selected"="index === selectedIndex"
                            ":class"="{ '-selected': index === selectedIndex }"
                            "@click"="selectResult(result)"
                        {
                            span ."m-textAutocomplete__emoji" x-text="result.emoji" {}
                            span ."m-textAutocomplete__shortcode" x-text="':' + result.shortcode + ':'" {}
                        }
                    }
                }
            }
            div x-show="results.length === 0 && query.length > 0" ."m-textAutocomplete__empty" {
                "No matches found"
            }
        }
    }
}

/// Renders a user avatar image.
pub fn avatar(class: &str, src: impl maud::Render, alt: &str) -> Markup {
    html! {
        // width/height attributes prevent layout shift while avatars load
        img .(class) ."u-userImage"
            src=(src)
            alt=(alt)
            width="43"
            height="43"
        { }
    }
}

/// Renders a button with an icon.
///
/// The icon class is automatically derived from the button class by appending
/// "Icon". For example, if `class` is "m-postView__fetchButton", the icon class
/// will be "m-postView__fetchButtonIcon".
#[bon::builder]
pub fn button(
    /// Base CSS class for the button (e.g., "m-postView__fetchButton")
    #[builder(start_fn)]
    class: &str,
    /// Button label text
    #[builder(start_fn)]
    label: &str,
    /// Whether the button is disabled (uses disabled attribute)
    disabled: Option<bool>,
    /// Whether to use -disabled class instead of disabled attribute
    disabled_class: Option<bool>,
    /// Button type attribute (defaults to "submit")
    button_type: Option<&str>,
    /// Optional variant modifier (e.g., "--danger")
    variant: Option<&str>,
    /// Optional onclick handler for non-ajax buttons
    onclick: Option<&str>,
    /// Optional form ID for buttons that submit external forms
    form: Option<&str>,
    /// Optional data-value attribute
    data_value: Option<&str>,
    /// Optional title/tooltip
    title: Option<&str>,
    /// Optional accessible name when the visible label does not name the action
    aria_label: Option<&str>,
    /// Hide the button when JavaScript is disabled.
    requires_js: Option<bool>,
    /// Form field name contributed by the submit button.
    name: Option<&str>,
    /// Form field value contributed by the submit button.
    value: Option<&str>,
    /// Override the owning form's submission destination.
    formaction: Option<&str>,
    /// Skip field validation for a cancellation or navigation action.
    formnovalidate: Option<bool>,
    /// Alpine expression that disables the button while a request is running.
    disabled_expression: Option<&str>,
    /// Use an existing icon class instead of deriving one from the button
    /// class.
    icon_class: Option<&str>,
) -> Markup {
    let disabled = disabled.unwrap_or(false);
    let disabled_class = disabled_class.unwrap_or(false);
    let requires_js = requires_js.unwrap_or(false);
    let button_type = button_type.unwrap_or("submit");
    let default_icon_class = format!("{class}Icon");
    let icon_class = icon_class.unwrap_or(&default_icon_class);

    let variant_class = variant.map(|v| format!("u-button{v}")).unwrap_or_default();

    html! {
        button
            .(class)
            ."u-button"
            ."u-requiresJs"[requires_js]
            .(variant_class)
            ."-disabled"[disabled_class]
            type=(button_type)
            disabled[disabled]
            onclick=[onclick]
            form=[form]
            data-value=[data_value]
            title=[title]
            aria-label=[aria_label]
            name=[name]
            value=[value]
            formaction=[formaction]
            formnovalidate[formnovalidate.unwrap_or(false)]
            ":disabled"=[disabled_expression]
        {
            span .(icon_class) ."u-buttonIcon" {}
            (label)
        }
    }
}

/// JavaScript for ajax loading state with delay.
/// Returns the @ajax:before and @ajax:after attribute values.
fn ajax_loading_js(button_selector: &str) -> (String, String) {
    let before = format!(
        "clearTimeout($el._lt); $el._lt = setTimeout(() => {button_selector}?.classList.add('-loading'), 150)"
    );
    let after = format!("clearTimeout($el._lt); {button_selector}?.classList.remove('-loading')");
    (before, after)
}

/// Helper struct for ajax loading attributes on forms.
///
/// Use this when you have a complex form that can't use `ajax_form` directly
/// but still wants the consistent loading pattern.
pub struct AjaxLoadingAttrs {
    pub before: String,
    pub after: String,
}

impl AjaxLoadingAttrs {
    /// Create loading attributes for a button with the given CSS selector.
    ///
    /// Example: `AjaxLoadingAttrs::new("$el.querySelector('.my-button')")`
    pub fn new(button_selector: &str) -> Self {
        let (before, after) = ajax_loading_js(button_selector);
        Self { before, after }
    }

    /// Create loading attributes for a `.u-button` inside the form.
    pub fn for_button() -> Self {
        Self::new("$el.querySelector('.u-button')")
    }

    /// Create loading attributes for a button with a specific class inside the
    /// form.
    pub fn for_class(class: &str) -> Self {
        Self::new(&format!("$el.querySelector('.{class}')"))
    }

    /// Create loading attributes for a button found via document.querySelector.
    ///
    /// Use this when the button is outside the form element.
    pub fn for_document_class(class: &str) -> Self {
        Self::new(&format!("document.querySelector('.{class}')"))
    }
}

/// Renders a form with a button that shows a loading state during ajax
/// requests.
///
/// This is the primary abstraction for ajax-enabled action buttons.
#[bon::builder]
pub fn ajax_form(
    /// Form action URL
    #[builder(start_fn)]
    action: &str,
    /// HTTP method ("get" or "post")
    #[builder(start_fn)]
    method: &str,
    /// Alpine ajax x-target attribute
    #[builder(start_fn)]
    x_target: &str,
    /// The button to render inside the form
    #[builder(start_fn)]
    button: Markup,
    /// Custom CSS selector for the button (defaults to ".u-button")
    button_selector: Option<&str>,
    /// Extra JavaScript to run before the request (e.g., confirm dialog).
    /// If this returns early (via preventDefault), loading won't be triggered.
    before_js: Option<&str>,
    /// Extra JavaScript to run after the request completes (e.g., opening
    /// dialogs)
    after_js: Option<&str>,
    /// Hidden form inputs
    hidden_inputs: Option<Markup>,
    /// Additional form CSS class
    form_class: Option<&str>,
    /// Additional form styles
    form_style: Option<&str>,
    /// Whether to autofocus after ajax completes
    autofocus: Option<bool>,
) -> Markup {
    let selector = button_selector.unwrap_or("$el.querySelector('.u-button')");
    let (loading_before, loading_after) = ajax_loading_js(selector);

    // Combine before_js with loading logic
    let ajax_before = match before_js {
        Some(js) => format!(
            "{js} clearTimeout($el._lt); $el._lt = setTimeout(() => {selector}?.classList.add('-loading'), 150)"
        ),
        None => loading_before,
    };

    // Combine loading cleanup with after_js
    let ajax_after = match after_js {
        Some(js) => format!("{loading_after}; {js}"),
        None => loading_after,
    };

    html! {
        form
            action=(action)
            method=(method)
            x-target=(x_target)
            "@ajax:before"=(ajax_before)
            "@ajax:after"=(ajax_after)
            class=[form_class]
            style=[form_style]
            x-autofocus[autofocus.unwrap_or(false)]
        {
            @if let Some(inputs) = hidden_inputs {
                (inputs)
            }
            (button)
        }
    }
}

/// Renders an ajax form with an integrated button.
///
/// This is a convenience function that combines `ajax_form` and `button`.
#[bon::builder]
pub fn ajax_button(
    // Form parameters
    /// Form action URL
    #[builder(start_fn)]
    action: &str,
    /// HTTP method ("get" or "post")
    #[builder(start_fn)]
    method: &str,
    /// Alpine ajax x-target attribute
    #[builder(start_fn)]
    x_target: &str,
    // Button parameters
    /// Base CSS class for the button
    #[builder(start_fn)]
    button_class: &str,
    /// Button label text
    #[builder(start_fn)]
    label: &str,
    /// Whether the button is disabled
    disabled: Option<bool>,
    /// Optional variant modifier (e.g., "--danger")
    variant: Option<&str>,
    // Form parameters
    /// Extra JavaScript to run before the request
    before_js: Option<&str>,
    /// Extra JavaScript to run after the request
    after_js: Option<&str>,
    /// Hidden form inputs
    hidden_inputs: Option<Markup>,
    /// Additional form CSS class
    form_class: Option<&str>,
    /// Additional form styles
    form_style: Option<&str>,
    /// Whether to autofocus after ajax completes
    autofocus: Option<bool>,
) -> Markup {
    let btn = button(button_class, label)
        .maybe_disabled(disabled)
        .maybe_variant(variant)
        .call();

    ajax_form(action, method, x_target, btn)
        .maybe_before_js(before_js)
        .maybe_after_js(after_js)
        .maybe_hidden_inputs(hidden_inputs)
        .maybe_form_class(form_class)
        .maybe_form_style(form_style)
        .maybe_autofocus(autofocus)
        .call()
}

/// Generates a script that closes a dialog when Escape is pressed.
///
/// The handler is registered only once per dialog (using a window property).
/// The dialog element should use `-active` class to indicate it's open.
pub fn dialog_escape_handler(dialog_id: &str) -> Markup {
    let handler_name = format!("_escHandler_{}", dialog_id.replace('-', "_"));
    html! {
        script {
            (maud::PreEscaped(format!(r#"
                if (!window.{handler_name}) {{
                    window.{handler_name} = function(e) {{
                        if (e.key === 'Escape') {{
                            document.querySelector('#{dialog_id}')?.classList.remove('-active');
                        }}
                    }};
                    document.addEventListener('keydown', window.{handler_name});
                }}
            "#)))
        }
    }
}

/// Renders a persona tag multi-select combobox widget.
///
/// Without JS, the checkboxes are displayed as a plain visible list.
/// With JS, they are wrapped in a dropdown toggled by a button.
#[bon::builder]
pub fn persona_tag_select(
    /// HTML name attribute for the checkboxes (e.g., "persona_tags" or
    /// "personas")
    #[builder(start_fn)]
    name: &str,
    /// Available tags to show as options
    available_tags: &BTreeSet<PersonaTag>,
    /// Tags that should be pre-checked
    selected_tags: &BTreeSet<PersonaTag>,
    /// Unique HTML id prefix for this instance
    id: &str,
    /// Label to show when no tags are selected (defaults to "Select tags")
    empty_label: Option<&str>,
) -> Markup {
    let empty_label = empty_label.unwrap_or("Select tags");
    let checked_labels: Vec<&str> = available_tags
        .iter()
        .filter(|t| selected_tags.contains(t))
        .map(PersonaTag::as_str)
        .collect();
    let toggle_label = if checked_labels.is_empty() {
        empty_label.to_string()
    } else {
        checked_labels.join(", ")
    };

    html! {
        div ."m-personaTagSelect" data-id=(id) data-empty-label=(empty_label) {
            // Toggle button — hidden by default, shown when JS adds .-initialized
            div ."m-personaTagSelect__toggle"
                tabindex="0"
                onclick="personaTagSelectToggle(this)"
            {
                span ."m-personaTagSelect__toggleLabel" { (toggle_label) }
                span ."m-personaTagSelect__toggleArrow" { "\u{25be}" }
            }

            div ."m-personaTagSelect__dropdown" {
                div ."m-personaTagSelect__options" {
                    @for tag in available_tags {
                        label ."m-personaTagSelect__option" {
                            input
                                type="checkbox"
                                name=(name)
                                value=(tag.as_str())
                                checked[selected_tags.contains(tag)]
                                onchange="personaTagSelectChanged(this)"
                            {}
                            span { (tag.as_str()) }
                        }
                    }
                }

                input
                    ."m-personaTagSelect__addInput"
                    type="text"
                    placeholder="custom"
                    maxlength="32"
                {}
            }
        }
    }
}
