//! Deck projections: clips and pages for the Android deck.

mod common;

use common::*;
use sounder_model::deck::DeckPageKind;
use sounder_model::{
    ClipPatch, Collection, CollectionKind, ContentRating, DeckSettings, Facet, Hotkey, MacroStep, Trigger, Visibility,
};

fn on_deck(name: &str, clip_ids: &[&str], on_deck: bool) -> Collection {
    Collection {
        id: String::new(),
        name: name.into(),
        emoji: "🎯".into(),
        sort: 0,
        on_deck,
        kind: CollectionKind::Manual { clip_ids: clip_ids.iter().map(|s| (*s).to_owned()).collect() },
    }
}

fn play_hotkey(trigger: Trigger, clip_id: &str, enabled: bool) -> Hotkey {
    Hotkey {
        id: String::new(),
        name: "play".into(),
        enabled,
        profile_id: None,
        trigger,
        steps: vec![MacroStep::PlayClip { clip_id: clip_id.into() }],
    }
}

fn page_ids(pages: &[sounder_model::deck::DeckPage]) -> Vec<&str> {
    pages.iter().map(|p| p.id.as_str()).collect()
}

#[test]
fn deck_clips_are_sorted_and_carry_hotkeys_and_facets() {
    let t = open();
    let b = add_tagged(&t, "beta", 2500, &[(Facet::Mood, &["funny"])]);
    let a = add_clip(&t, "Alpha", 500);
    let c = add_clip(&t, "Charlie", 500);
    t.set_favorite(&b.id, true).unwrap();
    t.save_hotkey(&play_hotkey(Trigger::DoubleTap { accelerator: "F8".into(), window_ms: 300 }, &b.id, true)).unwrap();
    t.save_hotkey(&play_hotkey(Trigger::Shortcut { accelerator: "F9".into() }, &c.id, false)).unwrap();

    let deck = t.deck_clips(&Visibility::default()).unwrap();
    assert_eq!(deck.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(), vec!["Alpha", "beta", "Charlie"], "case-insensitive name order");
    let db = &deck[1];
    assert_eq!(db.id, b.id);
    assert_eq!(db.hotkey.as_deref(), Some("F8 ×2"));
    assert!(db.is_favorite);
    assert_eq!(db.favorite_order, Some(0));
    assert_eq!(db.duration_ms, 2500);
    assert_eq!(db.color, b.settings.color);
    assert_eq!(db.emoji, b.settings.emoji);
    assert_eq!(db.facets[&Facet::Mood], vec!["funny"]);
    assert_eq!(db.facets[&Facet::Length], vec!["short"]);
    assert!(db.facets[&Facet::Status].contains(&"favorite".to_owned()));
    assert!(db.facets[&Facet::Status].contains(&"has-hotkey".to_owned()));
    assert_eq!(deck[0].id, a.id);
    assert_eq!(deck[0].hotkey, None);
    assert_eq!(deck[2].hotkey, None, "disabled hotkeys are not shown");

    // The single-clip projection matches the list entry.
    assert_eq!(t.deck_clip(&b.id, &Visibility::default()).unwrap().as_ref(), Some(db));
    assert_eq!(t.deck_clip("c_missing", &Visibility::default()).unwrap(), None);
}

#[test]
fn hidden_clips_are_not_on_the_deck() {
    let t = open();
    let a = add_clip(&t, "A", 500);
    add_clip(&t, "B", 500);
    t.update_clip(&a.id, &ClipPatch { content_rating: Some(ContentRating::Explicit), ..ClipPatch::default() }).unwrap();
    assert_eq!(t.deck_clips(&Visibility::default()).unwrap().len(), 1);
    assert_eq!(t.deck_clip(&a.id, &Visibility::default()).unwrap(), None);
    let show = Visibility { show_explicit: true, ..Visibility::default() };
    let shown = t.deck_clip(&a.id, &show).unwrap().unwrap();
    assert_eq!(shown.content_rating, ContentRating::Explicit);
    assert_eq!(t.deck_clips(&show).unwrap().len(), 2);
}

#[test]
fn page_order_and_contents() {
    let t = open();
    let fav2 = add_clip(&t, "Fav two", 500);
    let fav1 = add_clip(&t, "Fav one", 500);
    let sova = add_tagged(&t, "Sova dart", 500, &[(Facet::Agent, &["sova"])]);
    let jett = add_tagged(&t, "Jett dash", 500, &[(Facet::Agent, &["jett"])]);
    let jett2 = add_tagged(&t, "Another Jett", 500, &[(Facet::Agent, &["jett"])]);
    let custom = add_tagged(&t, "Bot line", 500, &[(Facet::Agent, &["aaa-bot"])]);
    add_tagged(&t, "Announcer", 500, &[(Facet::Agent, &["announcer"])]);
    t.set_favorite(&fav1.id, true).unwrap();
    t.set_favorite(&fav2.id, true).unwrap();
    let col = t.save_collection(&on_deck("Callouts", &[&jett.id, &sova.id], true)).unwrap();
    t.save_collection(&on_deck("Hidden", &[&jett.id], false)).unwrap();

    let pages = t.deck_pages(&Visibility::default(), &DeckSettings::default()).unwrap();
    let col_page = format!("col:{}", col.id);
    assert_eq!(page_ids(&pages), vec!["fav", col_page.as_str(), "agent:jett", "agent:sova", "agent:aaa-bot", "recent"]);

    assert_eq!(pages[0].kind, DeckPageKind::Favorites);
    assert_eq!(pages[0].clip_ids, vec![fav1.id.clone(), fav2.id.clone()], "favorite order, not name order");
    assert_eq!(pages[1].kind, DeckPageKind::Collection);
    assert_eq!(pages[1].title, "Callouts");
    assert_eq!(pages[1].emoji, "🎯");
    assert_eq!(pages[1].clip_ids, vec![jett.id.clone(), sova.id.clone()], "collection order");
    assert_eq!(pages[2].kind, DeckPageKind::Agent);
    assert_eq!(pages[2].title, "Jett");
    assert_eq!(pages[2].clip_ids, vec![jett2.id.clone(), jett.id.clone()], "agent pages are sorted by name");
    assert_eq!(pages[4].clip_ids, vec![custom.id.clone()]);
    assert_eq!(pages[5].kind, DeckPageKind::Recent);
    assert!(pages[5].clip_ids.is_empty());

    let only_core = DeckSettings { favorites_page: false, agent_pages: false, ..DeckSettings::default() };
    let pages = t.deck_pages(&Visibility::default(), &only_core).unwrap();
    assert_eq!(page_ids(&pages), vec![col_page.as_str(), "recent"]);
}

#[test]
fn pages_respect_visibility() {
    let t = open();
    let a = add_tagged(&t, "Explicit jett", 500, &[(Facet::Agent, &["jett"])]);
    let b = add_clip(&t, "Clean", 500);
    t.update_clip(&a.id, &ClipPatch { content_rating: Some(ContentRating::Explicit), ..ClipPatch::default() }).unwrap();
    t.set_favorite(&a.id, true).unwrap();
    t.set_favorite(&b.id, true).unwrap();
    let col = t.save_collection(&on_deck("Col", &[&a.id, &b.id], true)).unwrap();
    t.record_play(&a.id).unwrap();

    let pages = t.deck_pages(&Visibility::default(), &DeckSettings::default()).unwrap();
    assert_eq!(page_ids(&pages), vec!["fav".to_owned(), format!("col:{}", col.id), "recent".to_owned()], "no agent page without visible clips");
    for page in &pages {
        assert!(!page.clip_ids.contains(&a.id), "{} leaks a hidden clip", page.id);
    }
    let show = Visibility { show_explicit: true, ..Visibility::default() };
    let pages = t.deck_pages(&show, &DeckSettings::default()).unwrap();
    assert!(pages.iter().any(|p| p.id == "agent:jett"));
    assert_eq!(pages.last().unwrap().clip_ids, vec![a.id.clone()]);
}

#[test]
fn recent_page_is_newest_first_and_capped() {
    let t = open();
    let mut clips = Vec::new();
    for i in 0..26 {
        clips.push(add_clip(&t, &format!("Clip {i:02}"), 200));
    }
    for clip in &clips {
        t.record_play(&clip.id).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let pages = t.deck_pages(&Visibility::default(), &DeckSettings::default()).unwrap();
    let recent = pages.iter().find(|p| p.id == "recent").unwrap();
    assert_eq!(recent.clip_ids.len(), 24);
    assert_eq!(recent.clip_ids[0], clips[25].id);
    assert_eq!(recent.clip_ids[23], clips[2].id);
    assert!(!recent.clip_ids.contains(&clips[0].id));
}

#[test]
fn deleting_an_on_deck_collection_removes_its_page() {
    let t = open();
    let a = add_clip(&t, "A", 300);
    let col = t.save_collection(&on_deck("Col", &[&a.id], true)).unwrap();
    let pages = t.deck_pages(&Visibility::default(), &DeckSettings::default()).unwrap();
    assert_eq!(pages.len(), 3);
    t.delete_collection(&col.id).unwrap();
    let pages = t.deck_pages(&Visibility::default(), &DeckSettings::default()).unwrap();
    assert_eq!(page_ids(&pages), vec!["fav", "recent"]);
}
