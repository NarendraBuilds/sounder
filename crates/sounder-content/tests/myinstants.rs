//! Myinstants instant-page parsing (fixtures).

mod common;

use sounder_content::myinstants::parse_instant_page;
use url::Url;

#[test]
fn instant_page_with_all_markers() {
    let page = Url::parse("https://www.myinstants.com/en/instant/vine-boom-sound-70972/").unwrap();
    let parsed = parse_instant_page(&common::fixture("myinstants_instant.html"), &page);
    assert_eq!(parsed.title.as_deref(), Some("VINE BOOM SOUND"));
    assert_eq!(parsed.sound_url.unwrap().as_str(), "https://www.myinstants.com/media/sounds/vine-boom.mp3");
}

#[test]
fn page_without_meta_falls_back_to_title_and_first_sound_reference() {
    let page = Url::parse("https://www.myinstants.com/pt/instant/sad-violin-9/").unwrap();
    let parsed = parse_instant_page(&common::fixture("myinstants_no_meta.html"), &page);
    assert_eq!(parsed.title.as_deref(), Some("Sad Violin & Friends"));
    assert_eq!(parsed.sound_url.unwrap().as_str(), "https://www.myinstants.com/media/sounds/sad-violin_1.mp3?v=2");
}

#[test]
fn markers_are_tried_in_order_and_off_site_links_are_skipped() {
    let page = Url::parse("https://www.myinstants.com/en/instant/x-1/").unwrap();
    let html = r#"<meta property="og:audio" content="https://cdn.evil.example/x.mp3">
        <script>var preloadAudioUrl = "/media/sounds/second.mp3";</script>
        <button id="instant-page-button-element" data-url="/media/sounds/third.mp3"></button>"#;
    let parsed = parse_instant_page(html, &page);
    assert_eq!(parsed.sound_url.unwrap().as_str(), "https://www.myinstants.com/media/sounds/second.mp3");

    let html = r#"<button id="instant-page-button-element" data-url="/media/sounds/third.mp3"></button>"#;
    assert_eq!(parse_instant_page(html, &page).sound_url.unwrap().path(), "/media/sounds/third.mp3");

    let html = r#"<a href="https://www.myinstants.com/media/sounds/dl.wav" download>Download</a>"#;
    assert_eq!(parse_instant_page(html, &page).sound_url.unwrap().path(), "/media/sounds/dl.wav");
}

#[test]
fn garbage_input_yields_nothing() {
    let page = Url::parse("https://www.myinstants.com/en/instant/x-1/").unwrap();
    for html in ["", "<html", "<<<>>>", "preloadAudioUrl = ", "<meta property=\"og:audio\" content=\"javascript:alert(1)\">"] {
        let parsed = parse_instant_page(html, &page);
        assert_eq!(parsed.sound_url, None, "{html:?}");
    }
}
