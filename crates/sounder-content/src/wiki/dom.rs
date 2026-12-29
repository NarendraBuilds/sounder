//! A tiny, forgiving HTML tree builder for MediaWiki parser output.
//!
//! MediaWiki emits tidy HTML, so this only needs the basics: start/end tags with quoted attributes,
//! void elements, comments, raw-text elements (`script`, `style`), and the implicit closes of
//! `li`/`dd`/`dt`/`tr`/`td`/`th`. Unmatched end tags are ignored. Every walk is iterative, so deeply
//! nested input can't overflow the stack. Never panics.
//!
//! Hostile or broken input stays cheap: elements nested deeper than [`MAX_DEPTH`] are flattened
//! into their ancestor at that depth, and parsing stops after [`MAX_NODES`] nodes
//! ([`Dom::truncated`]). Open elements are counted per name, so end tags and implicit closes only
//! scan the (bounded) open-element stack when a matching element is open.

use std::collections::HashMap;

use crate::html::{decode_entities, tag_attrs};

/// Index of a node in [`Dom::nodes`]. The root is `0`. Children always have larger ids than their
/// parent (nodes are numbered in creation order).
pub(crate) type NodeId = usize;

/// Deepest element nesting kept (real quotes pages nest about 20 deep).
pub(crate) const MAX_DEPTH: usize = 256;
/// Most nodes built from one page (a real quotes page has about 25,000).
pub(crate) const MAX_NODES: usize = 400_000;

#[derive(Debug)]
pub(crate) enum Kind {
    Element { name: String, attrs: Vec<(String, String)> },
    /// Raw text (entities not decoded yet).
    Text(String),
}

#[derive(Debug)]
pub(crate) struct Node {
    pub kind: Kind,
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
}

#[derive(Debug)]
pub(crate) struct Dom {
    pub nodes: Vec<Node>,
    /// Parsing stopped at [`MAX_NODES`]: the tree holds only the start of the page.
    pub truncated: bool,
}

/// The open-element stack, with a count of open elements per name.
struct OpenStack {
    ids: Vec<NodeId>,
    names: Vec<String>,
    counts: HashMap<String, usize>,
    /// Start tags flattened at [`MAX_DEPTH`], per name: their end tags are swallowed.
    flattened: HashMap<String, usize>,
}

impl OpenStack {
    fn new() -> Self {
        Self { ids: vec![0], names: vec![String::new()], counts: HashMap::new(), flattened: HashMap::new() }
    }

    fn top(&self) -> NodeId {
        *self.ids.last().unwrap_or(&0)
    }

    fn is_open(&self, name: &str) -> bool {
        self.counts.get(name).is_some_and(|&c| c > 0)
    }

    fn push(&mut self, id: NodeId, name: &str) {
        self.ids.push(id);
        self.names.push(name.to_string());
        match self.counts.get_mut(name) {
            Some(c) => *c += 1,
            None => {
                self.counts.insert(name.to_string(), 1);
            }
        }
    }

    /// Close everything from stack position `pos` up (the root, position 0, stays open).
    fn truncate(&mut self, pos: usize) {
        let pos = pos.max(1);
        for name in self.names.drain(pos.min(self.names.len())..) {
            if let Some(c) = self.counts.get_mut(&name) {
                *c = c.saturating_sub(1);
            }
        }
        self.ids.truncate(pos);
    }

    /// Stack position of the innermost open `name`.
    fn position(&self, name: &str) -> Option<usize> {
        if !self.is_open(name) {
            return None;
        }
        self.names.iter().rposition(|n| n == name)
    }
}

const VOID: &[&str] =
    &["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr"];
const RAW_TEXT: &[&str] = &["script", "style", "textarea", "noscript"];

/// For an implicitly closed element: the open elements it closes, and the ones that stop the search.
fn implicit_close(name: &str) -> Option<(&'static [&'static str], &'static [&'static str])> {
    Some(match name {
        "li" => (&["li"], &["ul", "ol", "menu", "table"]),
        "dd" | "dt" => (&["dd", "dt"], &["dl", "table"]),
        "tr" => (&["tr", "td", "th"], &["table", "tbody", "thead", "tfoot"]),
        "td" | "th" => (&["td", "th"], &["tr", "table"]),
        "tbody" | "thead" | "tfoot" => (&["tbody", "thead", "tfoot", "tr", "td", "th"], &["table"]),
        _ => return None,
    })
}

fn tag_name(s: &str) -> String {
    s.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == ':').collect::<String>().to_ascii_lowercase()
}

/// End (exclusive) of the start tag beginning at `start` (`<`), honouring quoted attribute values.
fn tag_end(bytes: &[u8], start: usize) -> Option<usize> {
    let mut quote: Option<u8> = None;
    for (i, &b) in bytes.iter().enumerate().skip(start + 1) {
        match quote {
            Some(q) if b == q => quote = None,
            Some(_) => {}
            None if b == b'"' || b == b'\'' => quote = Some(b),
            None if b == b'>' => return Some(i + 1),
            None => {}
        }
    }
    None
}

fn find_from(haystack: &str, from: usize, needle: &str) -> Option<usize> {
    haystack.get(from..)?.find(needle).map(|p| p + from)
}

/// Case-insensitive search for `</name` from `from`.
fn find_close(lower: &str, from: usize, name: &str) -> Option<usize> {
    find_from(lower, from, &format!("</{name}"))
}

impl Dom {
    /// Build the tree. Text nodes keep their raw (undecoded) content.
    pub(crate) fn parse(html: &str) -> Self {
        let mut dom = Dom {
            nodes: vec![Node { kind: Kind::Element { name: "#root".into(), attrs: Vec::new() }, parent: None, children: Vec::new() }],
            truncated: false,
        };
        let bytes = html.as_bytes();
        let lower = html.to_ascii_lowercase();
        let mut stack = OpenStack::new();
        let mut i = 0;
        let mut text_start = 0;
        while i < bytes.len() {
            if dom.nodes.len() >= MAX_NODES {
                dom.truncated = true;
                return dom;
            }
            if bytes[i] != b'<' {
                i += 1;
                continue;
            }
            let next = bytes.get(i + 1).copied();
            let is_tag = matches!(next, Some(b'/' | b'!' | b'?')) || next.is_some_and(|b| b.is_ascii_alphabetic());
            if !is_tag {
                i += 1;
                continue;
            }
            dom.push_text(stack.top(), &html[text_start..i]);
            if html[i..].starts_with("<!--") {
                i = find_from(html, i + 4, "-->").map_or(bytes.len(), |p| p + 3);
            } else if matches!(next, Some(b'!' | b'?')) {
                i = find_from(html, i, ">").map_or(bytes.len(), |p| p + 1);
            } else if next == Some(b'/') {
                let name = tag_name(&html[i + 2..]);
                i = find_from(html, i, ">").map_or(bytes.len(), |p| p + 1);
                if let Some(c) = stack.flattened.get_mut(&name).filter(|c| **c > 0) {
                    *c -= 1;
                } else if let Some(pos) = stack.position(&name) {
                    stack.truncate(pos);
                }
            } else {
                let Some(end) = tag_end(bytes, i) else {
                    // Unterminated tag: treat the rest as text.
                    text_start = i;
                    break;
                };
                let raw = &html[i..end];
                let name = tag_name(&raw[1..]);
                if let Some((closes, stops)) = implicit_close(&name)
                    && closes.iter().any(|c| stack.is_open(c))
                {
                    // Close the outermost matching element below the nearest stop (a new `<tr>` closes
                    // the open `<td>` and its `<tr>`).
                    let mut cut = None;
                    for (pos, open) in stack.names.iter().enumerate().rev() {
                        if stops.contains(&open.as_str()) {
                            break;
                        }
                        if closes.contains(&open.as_str()) {
                            cut = Some(pos);
                        }
                    }
                    if let Some(pos) = cut.filter(|&p| p > 0) {
                        stack.truncate(pos);
                    }
                }
                let id = dom.push(stack.top(), Kind::Element { name: name.clone(), attrs: tag_attrs(raw) });
                i = end;
                let self_closing = raw.ends_with("/>");
                if RAW_TEXT.contains(&name.as_str()) {
                    // Skip the element's content entirely.
                    i = find_close(&lower, i, &name).and_then(|p| find_from(html, p, ">")).map_or(bytes.len(), |p| p + 1);
                } else if !self_closing && !VOID.contains(&name.as_str()) {
                    if stack.ids.len() > MAX_DEPTH {
                        // Too deep: the element stays empty and its content goes to the open parent.
                        *stack.flattened.entry(name).or_default() += 1;
                    } else {
                        stack.push(id, &name);
                    }
                }
            }
            text_start = i;
        }
        dom.push_text(stack.top(), html.get(text_start..).unwrap_or(""));
        dom
    }

    fn push(&mut self, parent: NodeId, kind: Kind) -> NodeId {
        let id = self.nodes.len();
        self.nodes.push(Node { kind, parent: Some(parent), children: Vec::new() });
        self.nodes[parent].children.push(id);
        id
    }

    fn push_text(&mut self, parent: NodeId, text: &str) {
        if !text.is_empty() {
            self.push(parent, Kind::Text(text.to_string()));
        }
    }

    /// Element name (`None` for text nodes).
    pub(crate) fn name(&self, id: NodeId) -> Option<&str> {
        match &self.nodes.get(id)?.kind {
            Kind::Element { name, .. } => Some(name),
            Kind::Text(_) => None,
        }
    }

    pub(crate) fn is(&self, id: NodeId, name: &str) -> bool {
        self.name(id) == Some(name)
    }

    pub(crate) fn attr(&self, id: NodeId, key: &str) -> Option<&str> {
        match &self.nodes.get(id)?.kind {
            Kind::Element { attrs, .. } => attrs.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str()),
            Kind::Text(_) => None,
        }
    }

    pub(crate) fn has_class(&self, id: NodeId, class: &str) -> bool {
        self.attr(id, "class").is_some_and(|c| c.split_ascii_whitespace().any(|c| c == class))
    }

    pub(crate) fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.nodes.get(id)?.parent
    }

    pub(crate) fn children(&self, id: NodeId) -> &[NodeId] {
        self.nodes.get(id).map_or(&[], |n| n.children.as_slice())
    }

    /// All nodes below `id` (excluding it) in document order.
    #[cfg(test)]
    pub(crate) fn descendants(&self, id: NodeId) -> Vec<NodeId> {
        let mut out = Vec::new();
        let mut todo: Vec<NodeId> = self.children(id).iter().rev().copied().collect();
        while let Some(n) = todo.pop() {
            out.push(n);
            todo.extend(self.children(n).iter().rev());
        }
        out
    }

    /// First descendant element satisfying `pred`, in document order (stops at the first match).
    pub(crate) fn find(&self, id: NodeId, pred: impl Fn(NodeId) -> bool) -> Option<NodeId> {
        let mut todo: Vec<NodeId> = self.children(id).iter().rev().copied().collect();
        while let Some(n) = todo.pop() {
            if self.name(n).is_some() {
                if pred(n) {
                    return Some(n);
                }
                todo.extend(self.children(n).iter().rev());
            }
        }
        None
    }

    /// Nearest ancestor (excluding `id`) satisfying `pred`.
    pub(crate) fn ancestor(&self, id: NodeId, pred: impl Fn(NodeId) -> bool) -> Option<NodeId> {
        let mut cur = self.parent(id);
        while let Some(n) = cur {
            if pred(n) {
                return Some(n);
            }
            cur = self.parent(n);
        }
        None
    }

    /// Visible text below `id` with entities decoded and whitespace collapsed. Subtrees for which
    /// `skip` returns true are left out; `<br>` and block boundaries become spaces.
    pub(crate) fn text(&self, id: NodeId, skip: impl Fn(NodeId) -> bool) -> String {
        let mut raw = String::new();
        let mut todo: Vec<NodeId> = self.children(id).iter().rev().copied().collect();
        while let Some(n) = todo.pop() {
            match &self.nodes[n].kind {
                Kind::Text(t) => raw.push_str(t),
                Kind::Element { name, .. } => {
                    if skip(n) {
                        continue;
                    }
                    if is_spacing(name) {
                        raw.push(' ');
                    }
                    todo.extend(self.children(n).iter().rev());
                }
            }
        }
        crate::html::collapse_ws(&decode_entities(&raw))
    }
}

/// Elements whose boundaries separate words.
fn is_spacing(name: &str) -> bool {
    matches!(name, "br" | "p" | "div" | "li" | "td" | "th" | "tr" | "dd" | "dt" | "ul" | "ol" | "dl" | "table" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first(dom: &Dom, name: &str) -> NodeId {
        dom.find(0, |n| dom.is(n, name)).unwrap_or_else(|| panic!("no <{name}>"))
    }

    #[test]
    fn builds_a_tree_with_attributes_and_void_elements() {
        let dom = Dom::parse(r#"<div class="a b" data-x='1>2'><img src="x.png"><p>Hi &amp; <b>bye</b><br/>now</p></div>"#);
        let div = first(&dom, "div");
        assert!(dom.has_class(div, "b"));
        assert_eq!(dom.attr(div, "data-x"), Some("1>2"));
        let img = first(&dom, "img");
        assert!(dom.children(img).is_empty());
        let p = first(&dom, "p");
        assert_eq!(dom.parent(p), Some(div));
        assert_eq!(dom.text(p, |_| false), "Hi & bye now");
    }

    #[test]
    fn skips_comments_scripts_and_unmatched_end_tags() {
        let dom = Dom::parse("<ul><li>a<!-- <li>no</li> --></span>b<script>if (a < b) { x('</li>') }</script></li></ul>");
        let li = first(&dom, "li");
        assert_eq!(dom.text(li, |_| false), "ab");
        assert_eq!(dom.descendants(0).iter().filter(|&&n| dom.is(n, "li")).count(), 1);
    }

    #[test]
    fn implicit_closes_for_list_items_and_cells() {
        let dom = Dom::parse("<ul><li>one<li>two</ul><table><tr><td>a<td>b<tr><td>c</table>");
        let lis: Vec<_> = dom.descendants(0).into_iter().filter(|&n| dom.is(n, "li")).collect();
        assert_eq!(lis.len(), 2);
        assert_eq!(dom.parent(lis[1]), dom.parent(lis[0]));
        let tds: Vec<_> = dom.descendants(0).into_iter().filter(|&n| dom.is(n, "td")).collect();
        assert_eq!(tds.len(), 3);
        assert!(tds.iter().all(|&td| dom.is(dom.parent(td).unwrap_or(0), "tr")));
    }

    #[test]
    fn nested_lists_keep_their_parent() {
        let dom = Dom::parse("<ul><li>outer<ul><li>inner</li></ul></li><li>next</li></ul>");
        let lis: Vec<_> = dom.descendants(0).into_iter().filter(|&n| dom.is(n, "li")).collect();
        assert_eq!(lis.len(), 3);
        assert!(dom.ancestor(lis[1], |n| n == lis[0]).is_some());
        assert!(dom.ancestor(lis[2], |n| n == lis[0]).is_none());
    }

    #[test]
    fn survives_garbage() {
        for html in ["", "<", "a < b", "<div", "</div></div>", "<a href='x>", "<!--", "<script>", "<<<>>>", "<p>\u{e9}t\u{e9}"] {
            let dom = Dom::parse(html);
            let _ = dom.text(0, |_| false);
        }
        let deep = "<span>".repeat(100_000) + "x";
        let dom = Dom::parse(&deep);
        assert_eq!(dom.text(0, |_| false), "x");
    }

    fn depth(dom: &Dom, id: NodeId) -> usize {
        let mut d = 0;
        let mut cur = dom.parent(id);
        while let Some(p) = cur {
            d += 1;
            cur = dom.parent(p);
        }
        d
    }

    #[test]
    fn nesting_is_capped_and_closes_still_match() {
        let html = "<div>".repeat(1000) + "<p>x</p>" + &"</div>".repeat(1000) + "<p>after</p>";
        let dom = Dom::parse(&html);
        assert!(!dom.truncated);
        assert!((0..dom.nodes.len()).all(|n| depth(&dom, n) <= MAX_DEPTH + 1));
        let ps: Vec<_> = dom.descendants(0).into_iter().filter(|&n| dom.is(n, "p")).collect();
        assert_eq!(ps.len(), 2);
        // Too deep: the paragraph stays empty and its text goes to the deepest open element.
        assert_eq!(dom.text(0, |_| false), "x after");
        // The flattened end tags are swallowed, so the last paragraph is back at the top.
        assert_eq!(dom.parent(ps[1]), Some(0));
        assert_eq!(dom.text(ps[1], |_| false), "after");
    }

    #[test]
    fn node_count_is_capped() {
        let dom = Dom::parse(&"<i>".repeat(MAX_NODES + 10));
        assert!(dom.truncated);
        assert!(dom.nodes.len() <= MAX_NODES);
    }

    #[test]
    fn hostile_markup_stays_fast() {
        let started = std::time::Instant::now();
        for html in [
            "<b>".repeat(100_000) + &"</i>".repeat(100_000),
            "<span>".repeat(50_000) + &"<li>x".repeat(20_000) + &"<td>y".repeat(20_000),
        ] {
            let dom = Dom::parse(&html);
            let _ = dom.find(0, |n| dom.is(n, "audio"));
            let _ = dom.text(0, |_| false);
        }
        assert!(started.elapsed() < std::time::Duration::from_secs(10), "{:?}", started.elapsed());
    }
}
