//! Collections (manual and smart), favorites, clip edits and delete cleanup.

mod common;

use common::*;
use sounder_library::LibraryError;
use sounder_model::{
    ClipPatch, ClipQuery, ClipSettings, Collection, CollectionKind, ContentRating, Facet, Hotkey, MacroStep, Profile,
    SortOrder, Trigger, Visibility,
};

fn manual(name: &str, clip_ids: &[&str]) -> Collection {
    Collection {
        id: String::new(),
        name: name.into(),
        emoji: String::new(),
        sort: 0,
        on_deck: false,
        kind: CollectionKind::Manual { clip_ids: clip_ids.iter().map(|s| (*s).to_owned()).collect() },
    }
}

fn smart(name: &str, query: ClipQuery) -> Collection {
    Collection { id: String::new(), name: name.into(), emoji: "✨".into(), sort: 0, on_deck: false, kind: CollectionKind::Smart { query } }
}

fn hotkey(name: &str, steps: Vec<MacroStep>) -> Hotkey {
    Hotkey {
        id: String::new(),
        name: name.into(),
        enabled: true,
        profile_id: None,
        trigger: Trigger::Shortcut { accelerator: "CommandOrControl+Alt+1".into() },
        steps,
    }
}

#[test]
fn manual_collection_crud_and_order() {
    let t = open();
    let a = add_clip(&t, "A", 500);
    let b = add_clip(&t, "B", 500);
    let c = add_clip(&t, "C", 500);
    let col = t.save_collection(&manual("Mine", &[&c.id, &a.id, &c.id])).unwrap();
    assert!(col.id.starts_with("col_"), "{}", col.id);
    assert_eq!(col.emoji, "📁", "empty emoji gets the default");
    let CollectionKind::Manual { clip_ids } = &col.kind else { panic!("manual") };
    assert_eq!(clip_ids, &vec![c.id.clone(), a.id.clone()], "order kept, duplicates dropped");

    let col = t.add_to_collection(&col.id, &[b.id.clone(), a.id.clone()]).unwrap();
    assert_eq!(t.collection_clip_ids(&col.id, &Visibility::default()).unwrap(), vec![c.id.clone(), a.id.clone(), b.id.clone()]);
    let col = t.remove_from_collection(&col.id, &[c.id.clone(), "c_unknown".into()]).unwrap();
    assert_eq!(t.collection_clip_ids(&col.id, &Visibility::default()).unwrap(), vec![a.id.clone(), b.id.clone()]);

    // Queries restricted to the collection keep its order by default.
    let page = t.query(&ClipQuery { collection_id: Some(col.id.clone()), ..ClipQuery::default() }, &Visibility::default()).unwrap();
    assert_eq!(names(&page.clips), vec!["A", "B"]);
    let mut renamed = col.clone();
    renamed.name = "  Renamed ".into();
    renamed.sort = 3;
    let renamed = t.save_collection(&renamed).unwrap();
    assert_eq!(renamed.name, "Renamed");
    assert_eq!(t.collections().unwrap(), vec![renamed.clone()]);

    t.delete_collection(&col.id).unwrap();
    assert!(t.collections().unwrap().is_empty());
    assert!(matches!(t.delete_collection(&col.id), Err(LibraryError::NotFound(_))));
    // Clips survive their collection.
    assert_eq!(t.all_clips().unwrap().len(), 3);
}

#[test]
fn collection_validation() {
    let t = open();
    let a = add_clip(&t, "A", 500);
    assert!(matches!(t.save_collection(&manual("  ", &[])), Err(LibraryError::Invalid(_))));
    assert!(matches!(t.save_collection(&manual("X", &["c_nope"])), Err(LibraryError::NotFound(_))));
    let mut unknown = manual("X", &[]);
    unknown.id = "col_nope".into();
    assert!(matches!(t.save_collection(&unknown), Err(LibraryError::NotFound(_))));
    assert!(matches!(t.add_to_collection("col_nope", std::slice::from_ref(&a.id)), Err(LibraryError::NotFound(_))));
    let col = t.save_collection(&manual("X", &[])).unwrap();
    assert!(matches!(t.add_to_collection(&col.id, &["c_nope".into()]), Err(LibraryError::NotFound(_))));

    let s = t.save_collection(&smart("S", ClipQuery::default())).unwrap();
    assert!(matches!(t.add_to_collection(&s.id, std::slice::from_ref(&a.id)), Err(LibraryError::Invalid(_))));
    assert!(matches!(t.remove_from_collection(&s.id, std::slice::from_ref(&a.id)), Err(LibraryError::Invalid(_))));
    let bad_ref = smart("R", ClipQuery { collection_id: Some("col_missing".into()), ..ClipQuery::default() });
    assert!(matches!(t.save_collection(&bad_ref), Err(LibraryError::NotFound(_))));
}

#[test]
fn smart_collections_follow_their_query() {
    let t = open();
    add_tagged(&t, "Boom", 500, &[(Facet::MemeType, &["reaction"])]);
    add_tagged(&t, "Sad", 500, &[(Facet::MemeType, &["fail-sad"])]);
    let col = t
        .save_collection(&smart("Reactions", ClipQuery { facets: [(Facet::MemeType, vec!["reaction".to_owned()])].into(), ..ClipQuery::default() }))
        .unwrap();
    let ids = t.collection_clip_ids(&col.id, &Visibility::default()).unwrap();
    assert_eq!(ids.len(), 1);
    // New matching clips appear automatically.
    let bonk = add_tagged(&t, "Bonk", 500, &[(Facet::MemeType, &["reaction"])]);
    let ids = t.collection_clip_ids(&col.id, &Visibility::default()).unwrap();
    assert_eq!(ids.len(), 2);
    assert_eq!(ids[0], bonk.id, "smart collections use the query's sort (name)");
    // Visibility is the caller's, not the saved one.
    t.update_clip(&bonk.id, &ClipPatch { content_rating: Some(ContentRating::Explicit), ..ClipPatch::default() }).unwrap();
    assert_eq!(t.collection_clip_ids(&col.id, &Visibility::default()).unwrap().len(), 1);
    let show = Visibility { show_explicit: true, ..Visibility::default() };
    assert_eq!(t.collection_clip_ids(&col.id, &show).unwrap().len(), 2);

    // A smart collection with a limit.
    let limited = t.save_collection(&smart("Top", ClipQuery { limit: Some(1), sort: SortOrder::Name, ..ClipQuery::default() })).unwrap();
    assert_eq!(t.collection_clip_ids(&limited.id, &show).unwrap().len(), 1);
}

#[test]
fn smart_collections_can_nest_but_not_cycle() {
    let t = open();
    let a = add_tagged(&t, "A", 500, &[(Facet::Mood, &["funny"])]);
    add_tagged(&t, "B", 500, &[(Facet::Mood, &["sad"])]);
    let base = t.save_collection(&manual("Base", &[&a.id])).unwrap();
    let s1 = t.save_collection(&smart("S1", ClipQuery { collection_id: Some(base.id.clone()), ..ClipQuery::default() })).unwrap();
    let s2 = t.save_collection(&smart("S2", ClipQuery { collection_id: Some(s1.id.clone()), ..ClipQuery::default() })).unwrap();
    assert_eq!(t.collection_clip_ids(&s2.id, &Visibility::default()).unwrap(), vec![a.id.clone()]);

    // Self reference and indirect cycles are rejected.
    let mut selfref = s1.clone();
    selfref.kind = CollectionKind::Smart { query: ClipQuery { collection_id: Some(s1.id.clone()), ..ClipQuery::default() } };
    assert!(matches!(t.save_collection(&selfref), Err(LibraryError::Invalid(_))));
    let mut cycle = s1.clone();
    cycle.kind = CollectionKind::Smart { query: ClipQuery { collection_id: Some(s2.id.clone()), ..ClipQuery::default() } };
    assert!(matches!(t.save_collection(&cycle), Err(LibraryError::Invalid(_))));

    // Deleting the base leaves the smart collections empty, not broken.
    t.delete_collection(&base.id).unwrap();
    assert!(t.collection_clip_ids(&s2.id, &Visibility::default()).unwrap().is_empty());
}

#[test]
fn favorites_order() {
    let t = open();
    let a = add_clip(&t, "A", 500);
    let b = add_clip(&t, "B", 500);
    let c = add_clip(&t, "C", 500);
    let fa = t.set_favorite(&a.id, true).unwrap();
    let fb = t.toggle_favorite(&b.id).unwrap();
    let fc = t.set_favorite(&c.id, true).unwrap();
    assert!(fa.is_favorite && fb.is_favorite && fc.is_favorite);
    assert!(fa.favorite_order < fb.favorite_order && fb.favorite_order < fc.favorite_order, "appended in order");
    let v = t.version();
    t.set_favorite(&a.id, true).unwrap();
    assert_eq!(t.version(), v, "no-op favorite does not bump");

    t.reorder_favorites(&[c.id.clone(), a.id.clone(), "c_unknown".into()]).unwrap();
    let fav = |id: &str| t.get_clip(id).unwrap().unwrap().favorite_order;
    assert_eq!((fav(&c.id), fav(&a.id), fav(&b.id)), (Some(0), Some(1), Some(2)), "unlisted favorites keep their order after");

    let un = t.toggle_favorite(&a.id).unwrap();
    assert!(!un.is_favorite);
    assert_eq!(un.favorite_order, None);
    let page = t.query(&ClipQuery { sort: SortOrder::FavoriteOrder, ..ClipQuery::default() }, &Visibility::default()).unwrap();
    assert_eq!(names(&page.clips), vec!["C", "B", "A"]);
    assert!(matches!(t.set_favorite("c_nope", true), Err(LibraryError::NotFound(_))));
    assert!(matches!(t.toggle_favorite("c_nope"), Err(LibraryError::NotFound(_))));
}

#[test]
fn update_clip_validates_and_recomputes_duration() {
    let t = open();
    let clip = add_clip(&t, "Clip", 4000);
    let settings = ClipSettings { start_ms: 1000, end_ms: Some(3000), volume_db: 50.0, color: "#FF0000".into(), ..ClipSettings::default() };
    let updated = t.update_clip(&clip.id, &ClipPatch { settings: Some(settings), ..ClipPatch::default() }).unwrap();
    assert_eq!(updated.duration_ms, 2000);
    assert_eq!(updated.settings.volume_db, 6.0, "clamped");
    assert_eq!(updated.settings.color, "#ff0000");
    let fast = ClipSettings { speed: 2.0, ..ClipSettings::default() };
    assert_eq!(t.update_clip(&clip.id, &ClipPatch { settings: Some(fast), ..ClipPatch::default() }).unwrap().duration_ms, 2000);

    let bad_trim = ClipSettings { start_ms: 3000, end_ms: Some(2000), ..ClipSettings::default() };
    assert!(matches!(t.update_clip(&clip.id, &ClipPatch { settings: Some(bad_trim), ..ClipPatch::default() }), Err(LibraryError::Invalid(_))));
    let nan = ClipSettings { pitch_st: f32::NAN, ..ClipSettings::default() };
    assert!(matches!(t.update_clip(&clip.id, &ClipPatch { settings: Some(nan), ..ClipPatch::default() }), Err(LibraryError::Invalid(_))));
    assert!(matches!(t.update_clip(&clip.id, &ClipPatch { name: Some("   ".into()), ..ClipPatch::default() }), Err(LibraryError::Invalid(_))));
    assert!(matches!(t.update_clip("c_nope", &ClipPatch::default()), Err(LibraryError::NotFound(_))));

    // Tag patches replace listed facets; an empty list clears one.
    let mut tags = std::collections::BTreeMap::new();
    tags.insert(Facet::Mood, vec!["Funny".to_owned(), "funny".to_owned()]);
    tags.insert(Facet::Custom, vec!["x".to_owned()]);
    let tagged = t.update_clip(&clip.id, &ClipPatch { tags: Some(tags), ..ClipPatch::default() }).unwrap();
    assert_eq!(tagged.tags[&Facet::Mood], vec!["funny"]);
    let mut clear = std::collections::BTreeMap::new();
    clear.insert(Facet::Custom, Vec::new());
    let cleared = t.update_clip(&clip.id, &ClipPatch { tags: Some(clear), ..ClipPatch::default() }).unwrap();
    assert!(!cleared.tags.contains_key(&Facet::Custom));
    assert_eq!(cleared.tags[&Facet::Mood], vec!["funny"], "unlisted facets are kept");

    let renamed = t.update_clip(&clip.id, &ClipPatch { name: Some("New name".into()), ..ClipPatch::default() }).unwrap();
    assert_eq!(t.get_clip(&clip.id).unwrap().unwrap(), renamed);
}

#[test]
fn delete_cleans_collections_hotkeys_files_and_favorites() {
    let t = open();
    let a = add_clip(&t, "A", 500);
    let b = add_clip(&t, "B", 500);
    t.set_favorite(&a.id, true).unwrap();
    let col = t.save_collection(&manual("Col", &[&a.id, &b.id])).unwrap();
    let only_a = t.save_hotkey(&hotkey("Play A", vec![MacroStep::PlayClip { clip_id: a.id.clone() }])).unwrap();
    let mixed = t
        .save_hotkey(&hotkey("Mixed", vec![MacroStep::PlayClip { clip_id: a.id.clone() }, MacroStep::PlayClip { clip_id: b.id.clone() }]))
        .unwrap();
    let path_a = t.clip_path(&a.id).unwrap();
    assert!(path_a.exists());

    t.delete_clips(&[a.id.clone(), a.id.clone(), "c_unknown".into()]).unwrap();
    assert!(t.get_clip(&a.id).unwrap().is_none());
    assert!(!path_a.exists(), "file removed");
    assert_eq!(t.collection_clip_ids(&col.id, &Visibility::default()).unwrap(), vec![b.id.clone()]);
    let hotkeys = t.hotkeys().unwrap();
    let only_a = hotkeys.iter().find(|h| h.id == only_a.id).unwrap();
    assert!(only_a.steps.is_empty());
    assert!(!only_a.enabled, "hotkeys left without steps are disabled");
    let mixed = hotkeys.iter().find(|h| h.id == mixed.id).unwrap();
    assert_eq!(mixed.steps, vec![MacroStep::PlayClip { clip_id: b.id.clone() }]);
    assert!(mixed.enabled);
    assert!(matches!(t.playback_buffer(&a.id), Err(LibraryError::NotFound(_))));

    let v = t.version();
    t.delete_clips(&["c_unknown".into()]).unwrap();
    t.delete_clips(&[]).unwrap();
    assert_eq!(t.version(), v, "deleting nothing does not bump");
}

#[test]
fn delete_collection_cleans_hotkeys_and_profiles() {
    let t = open();
    let a = add_clip(&t, "A", 500);
    let mut col = manual("Deck", &[&a.id]);
    col.on_deck = true;
    let col = t.save_collection(&col).unwrap();
    let hk = t
        .save_hotkey(&hotkey(
            "Random",
            vec![MacroStep::PlayRandom { collection_id: col.id.clone() }, MacroStep::SwitchDeckPage { page_id: format!("col:{}", col.id) }],
        ))
        .unwrap();
    let profile = t
        .save_profile(&Profile {
            id: String::new(),
            name: "Game".into(),
            emoji: String::new(),
            builtin: false,
            exe_names: vec!["game.exe".into()],
            preset_id: None,
            deck_page_id: Some(format!("col:{}", col.id)),
            competitive: false,
            game_binds: vec![],
            setup_hint: None,
        })
        .unwrap();
    t.delete_collection(&col.id).unwrap();
    let hk = t.hotkeys().unwrap().into_iter().find(|h| h.id == hk.id).unwrap();
    assert!(hk.steps.is_empty());
    assert!(!hk.enabled);
    let profile = t.profiles().unwrap().into_iter().find(|p| p.id == profile.id).unwrap();
    assert_eq!(profile.deck_page_id, None);
}

#[test]
fn record_play_counts_without_bumping_the_version() {
    let t = open();
    let a = add_clip(&t, "A", 500);
    let v = t.version();
    t.record_play(&a.id).unwrap();
    t.record_play(&a.id).unwrap();
    assert_eq!(t.version(), v);
    let clip = t.get_clip(&a.id).unwrap().unwrap();
    assert_eq!(clip.play_count, 2);
    assert!(clip.last_played_at.is_some());
    assert!(matches!(t.record_play("c_nope"), Err(LibraryError::NotFound(_))));
}
