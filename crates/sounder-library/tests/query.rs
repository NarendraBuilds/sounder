//! Queries: facet filters (AND across facets, OR within), fuzzy text, sorts, pagination,
//! facet counts and visibility.

mod common;

use std::collections::BTreeMap;

use common::*;
use sounder_model::{
    ClipPatch, ClipQuery, ContentRating, Facet, LoudnessProfile, SortOrder, Visibility,
};

fn facets(list: &[(Facet, &[&str])]) -> BTreeMap<Facet, Vec<String>> {
    list.iter().map(|(f, v)| (*f, v.iter().map(|s| (*s).to_owned()).collect())).collect()
}

fn q(list: &[(Facet, &[&str])]) -> ClipQuery {
    ClipQuery { facets: facets(list), ..ClipQuery::default() }
}

/// Library with a small tagged catalogue.
fn catalogue() -> TestLib {
    let t = open();
    add_tagged(&t, "Vine Boom", 900, &[(Facet::MemeType, &["reaction"]), (Facet::Mood, &["funny"]), (Facet::Category, &["memes"])]);
    add_tagged(&t, "Sad Trombone", 2500, &[(Facet::MemeType, &["fail-sad"]), (Facet::Mood, &["sad"]), (Facet::Category, &["memes"])]);
    add_tagged(&t, "Bruh", 600, &[(Facet::MemeType, &["reaction"]), (Facet::Mood, &["sarcastic"]), (Facet::Category, &["memes"])]);
    add_tagged(&t, "MLG Air Horn", 4000, &[(Facet::MemeType, &["hype-victory"]), (Facet::Mood, &["hype"]), (Facet::Category, &["memes"])]);
    add_tagged(&t, "Jett Ult", 9000, &[(Facet::Agent, &["jett"]), (Facet::Category, &["valorant"]), (Facet::LineType, &["ultimate"])]);
    add_tagged(&t, "Rimshot", 1200, &[(Facet::Category, &["sfx"])]);
    t
}

fn all(t: &TestLib, query: &ClipQuery) -> Vec<String> {
    t.query(query, &Visibility::default()).unwrap().clips.into_iter().map(|c| c.name).collect()
}

#[test]
fn empty_query_returns_everything_by_name() {
    let t = catalogue();
    let page = t.query(&ClipQuery::default(), &Visibility::default()).unwrap();
    assert_eq!(page.total, 6);
    assert_eq!(names(&page.clips), vec!["Bruh", "Jett Ult", "MLG Air Horn", "Rimshot", "Sad Trombone", "Vine Boom"]);
}

#[test]
fn values_within_a_facet_are_ored() {
    let t = catalogue();
    let names = all(&t, &q(&[(Facet::MemeType, &["reaction", "fail-sad"])]));
    assert_eq!(names, vec!["Bruh", "Sad Trombone", "Vine Boom"]);
}

#[test]
fn facets_are_anded() {
    let t = catalogue();
    let names = all(&t, &q(&[(Facet::MemeType, &["reaction", "fail-sad"]), (Facet::Mood, &["funny", "sad"])]));
    assert_eq!(names, vec!["Sad Trombone", "Vine Boom"]);
    assert!(all(&t, &q(&[(Facet::MemeType, &["reaction"]), (Facet::Agent, &["jett"])])).is_empty());
    // An empty value list does not filter.
    assert_eq!(all(&t, &q(&[(Facet::MemeType, &[])])).len(), 6);
}

#[test]
fn derived_facets_can_be_filtered() {
    let t = catalogue();
    assert_eq!(all(&t, &q(&[(Facet::Length, &["micro"])])), vec!["Bruh", "Vine Boom"]);
    assert_eq!(all(&t, &q(&[(Facet::Length, &["long"])])), vec!["Jett Ult"]);
    assert_eq!(all(&t, &q(&[(Facet::Length, &["short", "medium"])])), vec!["MLG Air Horn", "Rimshot", "Sad Trombone"]);
    assert_eq!(all(&t, &q(&[(Facet::Source, &["local"])])).len(), 6);
    assert_eq!(all(&t, &q(&[(Facet::Status, &["never-played"])])).len(), 6);
    assert_eq!(all(&t, &q(&[(Facet::Status, &["recently-added"])])).len(), 6);
    let bruh = t.query(&q(&[(Facet::Length, &["micro"])]), &Visibility::default()).unwrap().clips[0].clone();
    t.set_favorite(&bruh.id, true).unwrap();
    assert_eq!(all(&t, &q(&[(Facet::Status, &["favorite"])])), vec!["Bruh"]);
    t.record_play(&bruh.id).unwrap();
    assert_eq!(all(&t, &q(&[(Facet::Status, &["never-played"])])).len(), 5);
}

#[test]
fn fuzzy_text_search() {
    let t = catalogue();
    let text = |s: &str| ClipQuery { text: Some(s.into()), ..ClipQuery::default() };
    assert_eq!(all(&t, &text("trombone")), vec!["Sad Trombone"]);
    assert_eq!(all(&t, &text("trmbone")), vec!["Sad Trombone"], "typos still match");
    assert_eq!(all(&t, &text("airhorn")), vec!["MLG Air Horn"]);
    assert_eq!(all(&t, &text("VINE")), vec!["Vine Boom"], "case-insensitive");
    // Tags and their labels are searched too.
    assert!(all(&t, &text("jett")).contains(&"Jett Ult".to_owned()));
    assert!(all(&t, &text("valorant")).contains(&"Jett Ult".to_owned()));
    // Every word must match.
    assert!(all(&t, &text("vine trombone")).is_empty());
    assert!(all(&t, &text("zzzzqqq")).is_empty());
    // Blank text is no filter.
    assert_eq!(all(&t, &text("   ")).len(), 6);
    // Text combines with facets.
    let combined = ClipQuery { text: Some("boom".into()), facets: facets(&[(Facet::Mood, &["sad"])]), ..ClipQuery::default() };
    assert!(all(&t, &combined).is_empty());
}

#[test]
fn name_matches_rank_above_tag_matches() {
    let t = open();
    add_tagged(&t, "Something Else", 500, &[(Facet::MemeType, &["reaction"])]);
    add_tagged(&t, "Reaction Sound", 500, &[]);
    let page = t.query(&ClipQuery { text: Some("reaction".into()), ..ClipQuery::default() }, &Visibility::default()).unwrap();
    assert_eq!(names(&page.clips), vec!["Reaction Sound", "Something Else"]);
}

#[test]
fn transcripts_are_searched() {
    let t = catalogue();
    let clip = t.all_clips().unwrap().into_iter().find(|c| c.name == "Rimshot").unwrap();
    let patch = ClipPatch { transcript: Some("ba dum tss".into()), ..ClipPatch::default() };
    t.update_clip(&clip.id, &patch).unwrap();
    assert_eq!(all(&t, &ClipQuery { text: Some("tss".into()), ..ClipQuery::default() }), vec!["Rimshot"]);
}

#[test]
fn every_sort_order() {
    let t = catalogue();
    let by = |sort| all(&t, &ClipQuery { sort, ..ClipQuery::default() });
    assert_eq!(by(SortOrder::Name), vec!["Bruh", "Jett Ult", "MLG Air Horn", "Rimshot", "Sad Trombone", "Vine Boom"]);
    assert_eq!(by(SortOrder::Duration), vec!["Bruh", "Vine Boom", "Rimshot", "Sad Trombone", "MLG Air Horn", "Jett Ult"]);

    let clips = t.all_clips().unwrap();
    let id = |name: &str| clips.iter().find(|c| c.name == name).unwrap().id.clone();
    // RecentlyAdded: newest first (created_at ties broken by name).
    let added = by(SortOrder::RecentlyAdded);
    let mut expected: Vec<_> = clips.clone();
    expected.sort_by(|a, b| b.created_at.cmp(&a.created_at).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    assert_eq!(added, expected.iter().map(|c| c.name.clone()).collect::<Vec<_>>());

    // Plays: Rimshot x3, Bruh x1 then Jett x1 (Jett most recent).
    for _ in 0..3 {
        t.record_play(&id("Rimshot")).unwrap();
    }
    t.record_play(&id("Bruh")).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    t.record_play(&id("Jett Ult")).unwrap();
    let played = by(SortOrder::RecentlyPlayed);
    assert_eq!(played[0], "Jett Ult");
    assert_eq!(&played[3..], ["MLG Air Horn", "Sad Trombone", "Vine Boom"], "never played last, by name");
    let most = by(SortOrder::MostPlayed);
    assert_eq!(&most[..3], ["Rimshot", "Jett Ult", "Bruh"]);

    t.set_favorite(&id("Vine Boom"), true).unwrap();
    t.set_favorite(&id("Bruh"), true).unwrap();
    let fav = by(SortOrder::FavoriteOrder);
    assert_eq!(&fav[..2], ["Vine Boom", "Bruh"], "favorites first in favorite order");
    assert_eq!(&fav[2..], ["Jett Ult", "MLG Air Horn", "Rimshot", "Sad Trombone"]);

    // Relevance without text = name.
    assert_eq!(by(SortOrder::Relevance), by(SortOrder::Name));
}

#[test]
fn pagination_and_total() {
    let t = catalogue();
    let page = t.query(&ClipQuery { limit: Some(2), offset: Some(1), ..ClipQuery::default() }, &Visibility::default()).unwrap();
    assert_eq!(page.total, 6);
    assert_eq!(names(&page.clips), vec!["Jett Ult", "MLG Air Horn"]);
    let past = t.query(&ClipQuery { offset: Some(100), ..ClipQuery::default() }, &Visibility::default()).unwrap();
    assert_eq!(past.total, 6);
    assert!(past.clips.is_empty());
    let zero = t.query(&ClipQuery { limit: Some(0), ..ClipQuery::default() }, &Visibility::default()).unwrap();
    assert!(zero.clips.is_empty());
    assert_eq!(zero.total, 6);
}

#[test]
fn facet_counts_cover_the_whole_result() {
    let t = catalogue();
    let page = t.query(&ClipQuery { limit: Some(1), ..ClipQuery::default() }, &Visibility::default()).unwrap();
    let counts = &page.facet_counts;
    assert_eq!(counts[&Facet::MemeType]["reaction"], 2);
    assert_eq!(counts[&Facet::MemeType]["fail-sad"], 1);
    assert_eq!(counts[&Facet::Category]["memes"], 4);
    assert_eq!(counts[&Facet::Length]["micro"], 2);
    assert_eq!(counts[&Facet::ContentRating]["clean"], 6);
    assert_eq!(counts[&Facet::Source]["local"], 6);

    // With a filter, other facets count the filtered clips; the filtered facet itself shows what
    // the other values would add (OR semantics).
    let page = t.query(&q(&[(Facet::MemeType, &["reaction"])]), &Visibility::default()).unwrap();
    assert_eq!(page.total, 2);
    let counts = &page.facet_counts;
    assert_eq!(counts[&Facet::Mood].get("funny"), Some(&1));
    assert_eq!(counts[&Facet::Mood].get("sarcastic"), Some(&1));
    assert_eq!(counts[&Facet::Mood].get("sad"), None);
    assert_eq!(counts[&Facet::MemeType]["reaction"], 2);
    assert_eq!(counts[&Facet::MemeType]["fail-sad"], 1);
    assert_eq!(counts[&Facet::Category]["memes"], 2);
    assert!(!counts[&Facet::Category].contains_key("valorant"));
}

#[test]
fn visibility_hides_explicit_ear_rape_and_misleading() {
    let t = catalogue();
    let clips = t.all_clips().unwrap();
    let id = |name: &str| clips.iter().find(|c| c.name == name).unwrap().id.clone();
    t.update_clip(&id("Bruh"), &ClipPatch { content_rating: Some(ContentRating::Explicit), ..ClipPatch::default() }).unwrap();
    t.update_clip(&id("Vine Boom"), &ClipPatch { loudness_profile: Some(LoudnessProfile::EarRape), ..ClipPatch::default() }).unwrap();
    t.update_clip(&id("Rimshot"), &ClipPatch { misleading: Some(true), ..ClipPatch::default() }).unwrap();

    let default = all(&t, &ClipQuery::default());
    assert_eq!(default, vec!["Jett Ult", "MLG Air Horn", "Rimshot", "Sad Trombone"]);
    let everything = Visibility { show_explicit: true, show_ear_rape: true, hide_misleading: false };
    assert_eq!(t.query(&ClipQuery::default(), &everything).unwrap().total, 6);
    let competitive = Visibility { show_explicit: true, show_ear_rape: true, hide_misleading: true };
    assert_eq!(t.query(&ClipQuery::default(), &competitive).unwrap().total, 5);

    // query.visibility overrides the caller's visibility.
    let q = ClipQuery { visibility: Some(everything), ..ClipQuery::default() };
    assert_eq!(t.query(&q, &Visibility::default()).unwrap().total, 6);
    // Hidden clips are not counted either.
    let page = t.query(&ClipQuery::default(), &Visibility::default()).unwrap();
    assert!(!page.facet_counts[&Facet::ContentRating].contains_key("explicit"));
    assert_eq!(page.facet_counts[&Facet::MemeType].get("reaction"), None);
}

#[test]
fn unknown_collection_is_not_found() {
    let t = catalogue();
    let q = ClipQuery { collection_id: Some("col_missing".into()), ..ClipQuery::default() };
    assert!(matches!(t.query(&q, &Visibility::default()), Err(sounder_library::LibraryError::NotFound(_))));
}

#[test]
fn clip_facets_include_derived_values() {
    let t = catalogue();
    let clip = t.all_clips().unwrap().into_iter().find(|c| c.name == "Jett Ult").unwrap();
    let f = t.clip_facets(&clip);
    assert_eq!(f[&Facet::Agent], vec!["jett"]);
    assert_eq!(f[&Facet::Length], vec!["long"]);
    assert_eq!(f[&Facet::Loudness], vec!["normal"]);
    assert_eq!(f[&Facet::ContentRating], vec!["clean"]);
    assert_eq!(f[&Facet::Source], vec!["local"]);
    assert_eq!(f[&Facet::License], vec!["personalUse"]);
    assert!(f[&Facet::Status].contains(&"never-played".to_owned()));
}
