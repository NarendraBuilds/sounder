//! URL classification: importer and registry source for pasted links (no network).

use sounder_content::{ContentService, classify_url};
use sounder_model::UrlImportMethod::{self, *};

fn check(url: &str, method: UrlImportMethod, source: &str) {
    let c = classify_url(url);
    assert_eq!((c.method, c.source_id.as_str()), (method, source), "{url}: {c:?}");
    if method == Unsupported {
        assert!(c.unsupported_reason.as_deref().is_some_and(|r| !r.is_empty()), "{url}: reason");
    } else {
        assert!(c.unsupported_reason.is_none(), "{url}");
    }
}

#[test]
fn meme_soundboards() {
    check("https://www.myinstants.com/en/instant/vine-boom-sound-70972/", Myinstants, "myinstants");
    check("myinstants.com/instant/bruh-1/", Myinstants, "myinstants");
    check("https://www.myinstants.com/media/sounds/vine-boom.mp3", Direct, "myinstants");
    check("https://www.myinstants.com/en/search/?name=vine+boom", Unsupported, "myinstants");
    check("https://www.myinstants.com/en/index/us/", Unsupported, "myinstants");
    check("https://www.101soundboards.com/sounds/12345-bruh", YtDlp, "101soundboards");
    check("https://www.voicy.network/official-soundboards/memes/bruh", YtDlp, "voicy");
    check("https://blerp.com/soundbites/abc", YtDlp, "blerp");
    check("https://tuna.voicemod.net/sound/abc", YtDlp, "voicemod-tuna");
}

#[test]
fn myinstants_urls_are_canonicalised() {
    let c = classify_url("https://www.myinstants.com/en/instant/vine-boom-sound-70972/embed/?autoplay=1#x");
    assert_eq!(c.url, "https://www.myinstants.com/en/instant/vine-boom-sound-70972/");
}

#[test]
fn video_platforms() {
    check("https://www.youtube.com/watch?v=dQw4w9WgXcQ", YtDlp, "youtube");
    check("https://youtu.be/dQw4w9WgXcQ", YtDlp, "youtube");
    check("https://www.youtube.com/shorts/abc123", YtDlp, "youtube");
    check("https://m.youtube.com/watch?v=abc&t=10", YtDlp, "youtube");
    check("https://www.youtube.com/results?search_query=vine+boom", Unsupported, "youtube");
    check("https://www.youtube.com/@VALORANT", Unsupported, "youtube");
    check("https://www.youtube.com/playlist?list=PL123", Unsupported, "youtube");
    check("https://studio.youtube.com/channel/UC/music", Unsupported, "youtube-audio-library");
    check("https://www.tiktok.com/@user/video/7300000000000000000", YtDlp, "tiktok");
    check("https://www.tiktok.com/music/original-sound-7300000000000000000", YtDlp, "tiktok");
    check("https://vm.tiktok.com/ZMabc123/", YtDlp, "tiktok");
    check("https://www.tiktok.com/@user", Unsupported, "tiktok");
    check("https://ads.tiktok.com/business/creativecenter/inspiration/popular/music", Unsupported, "tiktok-creative-center");
    check("https://www.instagram.com/reel/Cxyz123/", YtDlp, "instagram");
    check("https://www.instagram.com/someone/", Unsupported, "instagram");
    check("https://www.reddit.com/r/MemeSounds/comments/abc/vine_boom/", YtDlp, "reddit");
    check("https://www.reddit.com/r/MemeSounds/", Unsupported, "reddit");
    check("https://x.com/someone/status/1234567890", YtDlp, "x");
    check("https://twitter.com/someone/status/1234567890", YtDlp, "x");
    check("https://x.com/someone", Unsupported, "x");
}

#[test]
fn sfx_and_reference_sites() {
    let c = classify_url("https://freesound.org/people/Benboncan/sounds/73581/");
    assert_eq!((c.method, c.source_id.as_str(), c.freesound_id), (Freesound, "freesound", Some(73581)));
    check("https://freesound.org/search/?q=sad+trombone", Unsupported, "freesound");
    check("https://cdn.pixabay.com/audio/2022/03/10/audio_abc.mp3", Direct, "pixabay");
    check("https://pixabay.com/sound-effects/search/whoosh/", Unsupported, "pixabay");
    check("https://www.zapsplat.com/music/whoosh/", Unsupported, "zapsplat");
    check("https://sound-effects.bbcrewind.co.uk/search?q=crowd", Unsupported, "bbc-sound-effects");
    check("https://knowyourmeme.com/memes/vine-boom", Unsupported, "knowyourmeme");
}

#[test]
fn valorant_sites() {
    check("https://static.wikia.nocookie.net/valorant/images/a/ab/Jett_Ult.ogg/revision/latest?cb=1", Direct, "valorant-wiki");
    check("https://valorant.fandom.com/wiki/Jett/Quotes", Unsupported, "valorant-wiki");
    check("https://valorant-api.com/v1/agents", Unsupported, "valorant-api");
    check("https://www.sounds-resource.com/pc_computer/valorant/sound/12345/", Unsupported, "sounds-resource");
    check("https://www.riotgames.com/en/legal", Unsupported, "riot-legal");
    check("https://developer.riotgames.com/apis", Unsupported, "riot-developer-portal");
}

#[test]
fn generic_links() {
    check("https://example.com/sounds/boom.mp3", Direct, "url");
    check("https://example.com/sounds/boom.OGG?dl=1", Direct, "url");
    let c = classify_url("https://example.com/some/page");
    assert_eq!((c.method, c.source_id.as_str(), c.needs_probe), (YtDlp, "url", true));
    assert!(!classify_url("https://www.youtube.com/watch?v=abc").needs_probe);
}

#[test]
fn invalid_input_is_unsupported() {
    for input in ["", "   ", "not a url", "ftp://example.com/a.mp3", "file:///C:/Windows/win.ini", "javascript:alert(1)"] {
        let c = classify_url(input);
        assert_eq!(c.method, Unsupported, "{input:?}");
        assert!(c.unsupported_reason.is_some(), "{input:?}");
    }
}

#[test]
fn every_classified_source_is_in_the_registry() {
    let ids: Vec<String> = ContentService::bundled_sources().into_iter().map(|s| s.id).collect();
    for url in [
        "https://www.myinstants.com/en/instant/x/",
        "https://www.101soundboards.com/sounds/1",
        "https://www.voicy.network/x",
        "https://blerp.com/x",
        "https://tuna.voicemod.net/x",
        "https://freesound.org/s/1/",
        "https://studio.youtube.com/x",
        "https://youtu.be/x",
        "https://ads.tiktok.com/x",
        "https://www.tiktok.com/@a/video/1",
        "https://www.instagram.com/reel/x/",
        "https://www.reddit.com/r/a/comments/b/",
        "https://x.com/a/status/1",
        "https://valorant.fandom.com/wiki/x",
        "https://valorant-api.com/x",
        "https://www.sounds-resource.com/x",
        "https://developer.riotgames.com/x",
        "https://www.riotgames.com/x",
        "https://pixabay.com/x",
        "https://www.zapsplat.com/x",
        "https://sound-effects.bbcrewind.co.uk/x",
        "https://knowyourmeme.com/x",
        "https://example.com/x",
    ] {
        let c = classify_url(url);
        assert!(ids.contains(&c.source_id), "{url}: source {} not in the registry", c.source_id);
    }
}
