use super::{Destination, SectionTab, button, section_tabs, timeline_destination_group};
use crate::routes::timeline::PendingCounts;

#[test]
fn shared_button_preserves_established_sizing_contract() {
    let stylesheet = include_str!("../../../assets/style.css");
    let shared_button_rule = stylesheet
        .split_once(".u-button {")
        .expect("shared button rule should exist")
        .1
        .split_once('}')
        .expect("shared button rule should be closed")
        .0;

    assert!(shared_button_rule.contains("min-width: 5rem;"));
    assert!(shared_button_rule.contains("max-width: 140px;"));
    assert!(shared_button_rule.contains("padding: 0.0rem .5rem;"));
    assert!(!shared_button_rule.contains("white-space"));

    let create_account_rule = stylesheet
        .split_once(".o-unlockScreen__generateButton {")
        .expect("create-account button rule should exist")
        .1
        .split_once('}')
        .expect("create-account button rule should be closed")
        .0;
    assert!(create_account_rule.contains("white-space: nowrap;"));
    assert!(create_account_rule.contains("max-width: unset;"));
}

#[test]
fn shared_button_supports_ordinary_form_actions_and_existing_icons() {
    let markup = button("m-example__submitButton", "Submit")
        .name("action")
        .value("cancel")
        .formaction("/post/link_dialog")
        .formnovalidate(true)
        .disabled_expression("loading")
        .icon_class("o-mediaList__closeButtonIcon")
        .call()
        .into_string();
    assert!(markup.contains("name=\"action\""));
    assert!(markup.contains("value=\"cancel\""));
    assert!(markup.contains("formaction=\"/post/link_dialog\""));
    assert!(markup.contains("formnovalidate"));
    assert!(markup.contains(":disabled=\"loading\""));
    assert!(markup.contains("class=\"o-mediaList__closeButtonIcon u-buttonIcon\""));
}

#[test]
fn javascript_requirement_preserves_button_icon_hook() {
    let markup = button("m-example__copyButton", "Copy")
        .button_type("button")
        .aria_label("Copy secret")
        .requires_js(true)
        .call()
        .into_string();
    let button_tag = markup
        .split_once('>')
        .expect("button should have an opening tag")
        .0;

    assert!(button_tag.contains("m-example__copyButton"));
    assert!(button_tag.contains("u-button"));
    assert!(button_tag.contains("u-requiresJs"));
    assert!(markup.contains("aria-label=\"Copy secret\""));
    assert!(markup.contains("class=\"m-example__copyButtonIcon u-buttonIcon\""));
}

#[test]
fn destination_group_renders_both_layouts_with_live_badges() {
    let counts = PendingCounts {
        followees: 2,
        network: 0,
        notifications: 120,
        shoutbox: 1,
        messages: 3,
    };
    let markup = timeline_destination_group(
        Some(Destination::Notifications),
        counts,
        true,
        Some("/profile/feed.atom"),
    )
    .into_string();

    assert!(markup.contains("class=\"o-appNavGroup\""));
    assert!(markup.contains(
        "x-data=\"badgeCounts({ followees: 2, network: 0, notifications: 120, shoutbox: 1, messages: 3 })\""
    ));
    assert!(markup.contains("@badges:updated.window=\"onUpdate($event.detail)\""));
    assert!(markup.contains("class=\"o-appNav -desktop\""));
    assert!(markup.contains("class=\"o-mobileTabs\""));
    assert!(markup.contains("class=\"o-mobileSheet\""));
    assert!(markup.contains("class=\"o-mobileSheet__utilities\""));
    assert!(markup.contains("aria-current=\"page\""));
    assert!(markup.contains("href=\"/following\""));
    assert!(markup.contains("href=\"/following/mutual\""));
    assert!(markup.contains("href=\"/following/power-2\""));
    assert!(markup.contains("href=\"/my\""));
    assert!(markup.contains("href=\"/my/posts\""));
    assert!(markup.contains("href=\"/my/replies\""));
    assert!(markup.contains("href=\"/profile/feed.atom\""));
    assert!(markup.contains("-pending"));
    assert!(markup.contains("o-appNav__item -nested"));

    for href in ["/my", "/my/posts", "/my/replies", "/following/mutual", "/following/power-2"]
    {
        assert_eq!(
            markup.matches(&format!("href=\"{href}\"")).count(),
            2,
            "{href} row should appear in desktop and mobile nav"
        );
    }

    let find_row = |href: &str| {
        markup
            .split("</a>")
            .find(|chunk| chunk.contains(&format!("href=\"{href}\"")))
            .unwrap_or_else(|| panic!("{href} row exists"))
    };

    for href in [
        "/my/posts",
        "/my/replies",
        "/following/mutual",
        "/following/power-2",
    ] {
        let row = find_row(href);
        assert!(
            row.contains("o-appNav__item -nested"),
            "{href} row should be indented"
        );
        assert!(
            !row.contains("o-appNav__count"),
            "{href} row must not render a count span"
        );
    }

    // Each expandable group (My Timeline + Following) appears once per layout.
    assert_eq!(
        markup.matches("class=\"o-appNav__subitems\"").count(),
        4,
        "My Timeline and Following groups should render in both nav layouts"
    );
    for label in ["My Timeline", "Following"] {
        assert_eq!(
            markup
                .matches(&format!("aria-label=\"Show {label} views\""))
                .count(),
            2,
            "the {label} group should expose a toggle in both layouts"
        );
    }
}

#[test]
fn destination_group_omits_live_state_and_feed_when_private() {
    let markup =
        timeline_destination_group(None, PendingCounts::default(), false, None).into_string();

    assert!(markup.contains("class=\"o-appNavGroup\""));
    assert!(!markup.contains("x-data"));
    assert!(!markup.contains("@badges:updated.window"));
    assert!(!markup.contains("aria-current"));
    assert!(!markup.contains("href=\"/profile/feed.atom\""));
}

#[test]
fn my_timeline_group_precedes_following_and_nests_its_views() {
    let markup =
        timeline_destination_group(None, PendingCounts::default(), false, None).into_string();

    let position = |href: &str| {
        markup
            .find(&format!("href=\"{href}\""))
            .unwrap_or_else(|| panic!("missing {href}"))
    };

    assert!(position("/my") < position("/my/posts"));
    assert!(position("/my/posts") < position("/my/replies"));
    assert!(position("/my/replies") < position("/following"));
    assert!(position("/following") < position("/following/mutual"));
    assert!(position("/following/mutual") < position("/following/power-2"));
    assert!(position("/following/power-2") < position("/network"));
}

#[test]
fn expandable_groups_open_when_a_child_view_is_active() {
    let open_groups = |markup: &str| markup.matches("class=\"o-appNav__subitems\" open").count();

    let my_posts = timeline_destination_group(
        Some(Destination::MyPosts),
        PendingCounts::default(),
        false,
        None,
    )
    .into_string();
    assert_eq!(
        open_groups(&my_posts),
        2,
        "My Timeline should expand in both layouts when My posts is active"
    );

    let power2 = timeline_destination_group(
        Some(Destination::FollowPower2),
        PendingCounts::default(),
        false,
        None,
    )
    .into_string();
    assert_eq!(
        open_groups(&power2),
        2,
        "Following should expand in both layouts when Follow² is active"
    );

    let network = timeline_destination_group(
        Some(Destination::Network),
        PendingCounts::default(),
        false,
        None,
    )
    .into_string();
    assert_eq!(
        open_groups(&network),
        0,
        "flat destinations should not expand any group"
    );
}

#[test]
fn composer_toggle_uses_the_blue_accent_and_five_to_one_shape() {
    let stylesheet = include_str!("../../../assets/style.css");

    assert!(stylesheet.contains("--color-plus-accent:"));
    assert!(stylesheet.contains("--color-plus-accent-hover:"));

    let toggle_rule = stylesheet
        .split_once(".m-newPostFormDisclosure__toggle {")
        .expect("composer toggle rule should exist")
        .1
        .split_once('}')
        .expect("composer toggle rule should be closed")
        .0;
    assert!(toggle_rule.contains("var(--color-plus-accent)"));
    assert!(toggle_rule.contains("color: white;"));
    assert!(
        toggle_rule.contains("aspect-ratio: 5 / 1"),
        "the toggle should be five times wider than tall"
    );
    assert!(
        toggle_rule.contains("max-width: 16rem"),
        "the desktop toggle should stay compact"
    );

    let mention_rule = stylesheet
        .split_once(".m-newPostFormDisclosure__mention {")
        .expect("profile mention hint rule should exist")
        .1
        .split_once('}')
        .expect("profile mention hint rule should be closed")
        .0;
    assert!(mention_rule.contains("font-size: 0.9rem;"));
    assert!(mention_rule.contains("overflow-wrap: anywhere;"));

    let icon_rule = stylesheet
        .split_once(".m-newPostFormDisclosure__icon {")
        .expect("composer icon rule should exist")
        .1
        .split_once('}')
        .expect("composer icon rule should be closed")
        .0;
    assert!(icon_rule.contains("display: none;"));
    assert!(icon_rule.contains("url('/assets/icons/plus.svg')"));

    let mobile_toggle_rule = stylesheet
        .split_once("/* Floating composer action button, clear of the mobile tab bar. */")
        .expect("mobile composer rule should exist")
        .1
        .split_once(".m-newPostFormDisclosure__toggle {")
        .expect("mobile composer toggle rule should exist")
        .1
        .split_once('}')
        .expect("mobile composer toggle rule should be closed")
        .0;
    assert!(mobile_toggle_rule.contains("position: fixed;"));
    assert!(mobile_toggle_rule.contains("width: 3.5rem;"));
    assert!(mobile_toggle_rule.contains("aspect-ratio: auto;"));

    for (key, icon) in [
        ("my-timeline", "circle-user"),
        ("my-posts", "pen-to-square"),
        ("my-replies", "reply"),
        ("follow-power-2", "follow-power-2"),
    ] {
        let rule = stylesheet
            .split(&format!(".o-appNav__icon.-{key} {{"))
            .nth(1)
            .unwrap_or_else(|| panic!("the {key} icon rule should exist"))
            .split_once('}')
            .expect("icon rule should be closed")
            .0;
        assert!(
            rule.contains(&format!("url('/assets/icons/{icon}.svg')")),
            "the {key} row should use the {icon} icon"
        );
    }
}

#[test]
fn mobile_tabs_mark_parent_views_and_the_more_sheet() {
    fn bar_markup(markup: &str) -> &str {
        markup
            .split_once("class=\"o-mobileTabs\"")
            .expect("mobile bar")
            .1
            .split_once("class=\"o-mobileSheet\"")
            .expect("more sheet")
            .0
    }

    let markup = timeline_destination_group(
        Some(Destination::Mutual),
        PendingCounts::default(),
        false,
        None,
    )
    .into_string();
    let bar = bar_markup(&markup);
    assert!(
        bar.contains("class=\"o-mobileTabs__item -active\" href=\"/following\""),
        "the Following tab should stay selected for its Mutual view"
    );
    assert!(bar.contains("aria-current=\"page\""));
    assert!(!bar.contains("href=\"/news\""));
    assert!(!markup.contains("class=\"o-mobileTabs__item -more -active\""));

    let markup = timeline_destination_group(
        Some(Destination::News),
        PendingCounts::default(),
        false,
        None,
    )
    .into_string();
    assert!(
        markup.contains("class=\"o-mobileTabs__item -more -active\""),
        "More should be selected for destinations inside the sheet"
    );
    assert!(markup.contains("class=\"o-mobileSheet__panel\""));
}

#[test]
fn section_tabs_render_native_links_and_mark_the_current_view() {
    let markup = section_tabs(
        "Following views",
        &[
            SectionTab {
                label: "All",
                href: "/following",
                active: false,
            },
            SectionTab {
                label: "Mutual",
                href: "/following/mutual",
                active: true,
            },
        ],
    )
    .into_string();

    assert!(markup.contains("class=\"o-sectionTabs\""));
    assert!(markup.contains("aria-label=\"Following views\""));
    assert!(markup.contains(
        "class=\"o-sectionTabs__item -active\" href=\"/following/mutual\" aria-current=\"page\""
    ));
    assert!(!markup.contains("href=\"/following\" aria-current"));
    assert!(!markup.contains("<button"));
}
