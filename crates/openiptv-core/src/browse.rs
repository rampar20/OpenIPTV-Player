//! Turning a catalog into what a browse screen lists.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::playlist::{CatalogItem, ItemKind};
use crate::settings::ChannelSort;

/// What a search compares titles against.
pub fn search_key(query: &str) -> String {
    query.trim().to_lowercase()
}

/// `key` comes from `search_key`. An empty one matches everything.
pub fn title_matches(title: &str, key: &str) -> bool {
    key.is_empty() || title.to_lowercase().contains(key)
}

/// How much of one section a search found. A title under several categories counts once here,
/// and once under each of its categories.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SectionMatches {
    pub kind: ItemKind,
    pub count: usize,
    pub categories: BTreeMap<String, usize>,
}

/// Adds up what a search finds, keeping LiveTV, Movies, and Series in that order.
pub(crate) struct MatchTally(Vec<SectionMatches>);

impl MatchTally {
    pub(crate) fn new() -> Self {
        Self(
            [ItemKind::Live, ItemKind::Movie, ItemKind::Series]
                .into_iter()
                .map(|kind| SectionMatches { kind, count: 0, categories: BTreeMap::new() })
                .collect(),
        )
    }

    pub(crate) fn add(&mut self, kind: ItemKind, group: &str, first_of_title: bool) {
        let Some(section) = self.0.iter_mut().find(|section| section.kind == kind) else {
            return;
        };
        section.count += usize::from(first_of_title);
        if let Some(count) = section.categories.get_mut(group) {
            *count += 1;
        } else {
            section.categories.insert(group.to_string(), 1);
        }
    }

    pub(crate) fn finish(self) -> Vec<SectionMatches> {
        self.0
    }
}

/// Which sections of a catalog hold titles matching `query`.
pub fn section_matches(catalog: &[CatalogItem], query: &str, hidden: impl Fn(ItemKind, &str) -> bool) -> Vec<SectionMatches> {
    let key = search_key(query);
    let mut tally = MatchTally::new();
    let mut seen = HashSet::new();
    for item in catalog {
        if !key.is_empty() && title_matches(&item.title, &key) && !hidden(item.kind, &item.group) {
            tally.add(item.kind, &item.group, seen.insert(item.id.as_str()));
        }
    }
    tally.finish()
}

/// How Movies and Series order a category's titles, chosen beside the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum TitleOrder {
    /// Newest added first. The default.
    #[default]
    Latest,
    /// Best rated first.
    Popular,
    Az,
    Za,
}

impl TitleOrder {
    pub const ALL: [TitleOrder; 4] = [TitleOrder::Latest, TitleOrder::Popular, TitleOrder::Az, TitleOrder::Za];

    pub fn label(self) -> &'static str {
        match self {
            TitleOrder::Latest => "Latest",
            TitleOrder::Popular => "Popular",
            TitleOrder::Az => "A-Z",
            TitleOrder::Za => "Z-A",
        }
    }
}

/// Orders titles as `order` asks. `key` gives each one's title, when it was added, and its
/// rating. A playlist that gives no dates or ratings, as an M3U file, keeps its own order for
/// Latest and Popular, and titles without one follow those with, in their own order.
pub fn order_titles<T, K: AsRef<str>>(items: &mut [T], order: TitleOrder, key: impl Fn(&T) -> (K, u64, u16)) {
    match order {
        TitleOrder::Latest => items.sort_by_key(|item| std::cmp::Reverse(key(item).1)),
        TitleOrder::Popular => items.sort_by_key(|item| std::cmp::Reverse(key(item).2)),
        TitleOrder::Az => items.sort_by_cached_key(|item| key(item).0.as_ref().to_lowercase()),
        TitleOrder::Za => {
            items.sort_by_cached_key(|item| std::cmp::Reverse(key(item).0.as_ref().to_lowercase()));
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TitleSort {
    None,
    Az,
    Za,
}

pub struct IndexedCategory {
    pub name: String,
    pub start: usize,
    pub count: usize,
    /// Listed but not fetched yet, as a panel's movie categories are until opened.
    pub pending: bool,
}

/// Adds categories that are known by name but not fetched yet, in `order`, among those already
/// indexed. Hidden ones, and those already listed, are left out.
pub fn add_pending_categories(categories: &mut Vec<IndexedCategory>, pending: &[String], hidden: &[String], order: &[String], end: usize) {
    let listed: HashSet<String> = categories.iter().map(|category| category.name.clone()).collect();
    for name in pending {
        if !listed.contains(name) && !hidden.contains(name) {
            categories.push(IndexedCategory { name: name.clone(), start: end, count: 0, pending: true });
        }
    }
    let rank: HashMap<&str, usize> = order.iter().enumerate().map(|(index, name)| (name.as_str(), index)).collect();
    categories.sort_by(|left, right| {
        let left_rank = rank.get(left.name.as_str()).copied().unwrap_or(usize::MAX);
        let right_rank = rank.get(right.name.as_str()).copied().unwrap_or(usize::MAX);
        left_rank.cmp(&right_rank).then_with(|| left.name.cmp(&right.name))
    });
}

/// Index one section of the active catalog. Hidden groups and other sections are left out.
/// Category order follows `order`; every returned category has at least one item.
pub fn build_browse_index(
    catalog: &[CatalogItem],
    kind: ItemKind,
    catchup_only: bool,
    query_lower: &str,
    hidden: &[String],
    order: &[String],
    title_sort: TitleSort,
) -> (Vec<usize>, Vec<IndexedCategory>) {
    let hidden: HashSet<&str> = hidden.iter().map(String::as_str).collect();
    let rank: HashMap<&str, usize> = order.iter().enumerate().map(|(index, name)| (name.as_str(), index)).collect();
    let mut indices = Vec::new();
    for (index, item) in catalog.iter().enumerate() {
        if item.kind != kind {
            continue;
        }
        if catchup_only && !item.catchup {
            continue;
        }
        if hidden.contains(item.group.as_str()) {
            continue;
        }
        if !title_matches(&item.title, query_lower) {
            continue;
        }
        indices.push(index);
    }
    if title_sort != TitleSort::None {
        let mut keyed: Vec<(usize, String)> = indices
            .iter()
            .copied()
            .map(|index| (index, catalog[index].title.to_ascii_lowercase()))
            .collect();
        keyed.sort_by(|left, right| match title_sort {
            TitleSort::Az => left.1.cmp(&right.1),
            TitleSort::Za => right.1.cmp(&left.1),
            TitleSort::None => std::cmp::Ordering::Equal,
        });
        indices = keyed.into_iter().map(|(index, _)| index).collect();
    }
    indices.sort_by(|&left, &right| {
        let left_rank = rank.get(catalog[left].group.as_str()).copied().unwrap_or(usize::MAX);
        let right_rank = rank.get(catalog[right].group.as_str()).copied().unwrap_or(usize::MAX);
        left_rank.cmp(&right_rank).then_with(|| catalog[left].group.cmp(&catalog[right].group))
    });

    let mut categories = Vec::new();
    let mut cursor = 0;
    while cursor < indices.len() {
        let name = catalog[indices[cursor]].group.clone();
        let start = cursor;
        cursor += 1;
        while cursor < indices.len() && catalog[indices[cursor]].group == name {
            cursor += 1;
        }
        categories.push(IndexedCategory {
            name,
            start,
            count: cursor - start,
            pending: false,
        });
    }
    (indices, categories)
}

/// `indices` with each title once. A title under several categories is listed under each, which
/// is right inside a category and wrong in a list of everything.
pub fn one_of_each(catalog: &[CatalogItem], indices: &[usize]) -> Vec<usize> {
    let mut seen = HashSet::with_capacity(indices.len());
    indices.iter().copied().filter(|index| seen.insert(catalog[*index].id.as_str())).collect()
}

#[cfg(test)]
mod one_of_each_tests {
    use super::*;
    use crate::playlist::catalog_from_m3u;

    #[test]
    fn a_search_counts_each_section_and_leaves_out_what_is_hidden() {
        let text = "#EXTM3U\n\
            #EXTINF:-1 group-title=\"News;General\",Évening News\nhttp://x.invalid/a\n\
            #EXTINF:-1 group-title=\"Hidden\",Secret News\nhttp://x.invalid/b\n\
            #EXTINF:-1 group-title=\"Sport\",Football\nhttp://x.invalid/c\n";
        let catalog = catalog_from_m3u(text).unwrap();
        let found = section_matches(&catalog, " éVENING ", |_, group| group == "Hidden");
        assert_eq!(found[0].kind, ItemKind::Live);
        assert_eq!(found[0].count, 1, "under two categories, but one title");
        assert_eq!(found[0].categories.len(), 2);
        assert_eq!(section_matches(&catalog, "news", |_, group| group == "Hidden")[0].count, 1);
        assert_eq!(found[1].count + found[2].count, 0);
        assert_eq!(section_matches(&catalog, "   ", |_, _| false)[0].count, 0, "no words, no search");
    }

    #[test]
    fn a_title_under_two_categories_counts_once() {
        let text = "#EXTM3U\n#EXTINF:-1 group-title=\"News;General\",Both\nhttp://x.invalid/a\n#EXTINF:-1 group-title=\"News\",One\nhttp://x.invalid/b\n";
        let catalog = catalog_from_m3u(text).unwrap();
        let (indices, categories) = build_browse_index(&catalog, ItemKind::Live, false, "", &[], &[], TitleSort::None);
        assert_eq!(indices.len(), 3);
        assert_eq!(categories.len(), 2);
        assert_eq!(one_of_each(&catalog, &indices).len(), 2);
    }
}

/// Put one category's channels in the viewer's chosen order.
pub fn sort_channels(items: &mut [CatalogItem], order: ChannelSort) {
    match order {
        ChannelSort::Default => {}
        ChannelSort::Az => items.sort_by_key(|item| item.title.to_lowercase()),
        ChannelSort::Za => {
            items.sort_by_key(|item| item.title.to_lowercase());
            items.reverse();
        }
    }
}

/// The nearest item after (or before) `id` in `order` that `usable` accepts.
pub fn neighbour<'a>(
    catalog: &'a [CatalogItem],
    order: &[usize],
    id: &str,
    delta: isize,
    usable: impl Fn(&CatalogItem) -> bool,
) -> Option<&'a CatalogItem> {
    let at = order.iter().position(|index| catalog.get(*index).is_some_and(|item| item.id == id))?;
    let before = order[..at].iter().rev();
    let after = order[at + 1..].iter();
    let side: Vec<&usize> = if delta < 0 { before.collect() } else { after.collect() };
    side.into_iter().filter_map(|index| catalog.get(*index)).find(|item| usable(item))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(title: &str, group: &str, kind: ItemKind) -> CatalogItem {
        CatalogItem {
            id: title.into(),
            title: title.into(),
            group: group.into(),
            kind,
            poster: None,
            backdrop: None,
            play_url: String::new(),
            user_agent: None,
            referrer: None,
            catchup: false,
            catchup_info: None,
            epg_id: None,
            added: 0,
            rating: 0,
            genres: Vec::new(),
            tmdb: None,
        }
    }

    #[test]
    fn neighbour_skips_what_cannot_play_and_stops_at_the_ends() {
        let catalog = [
            item("a", "G", ItemKind::Movie),
            item("b", "G", ItemKind::Movie),
            item("locked", "G", ItemKind::Movie),
            item("d", "G", ItemKind::Movie),
        ];
        let order = [0, 1, 2, 3];
        let open = |item: &CatalogItem| item.id != "locked";
        let id = |found: Option<&CatalogItem>| found.map(|item| item.id.clone());
        assert_eq!(id(neighbour(&catalog, &order, "b", 1, open)).as_deref(), Some("d"));
        assert_eq!(id(neighbour(&catalog, &order, "d", -1, open)).as_deref(), Some("b"));
        assert_eq!(id(neighbour(&catalog, &order, "a", -1, open)), None);
        assert_eq!(id(neighbour(&catalog, &order, "d", 1, open)), None);
        assert_eq!(id(neighbour(&catalog, &order, "gone", 1, open)), None);
    }

    #[test]
    fn index_keeps_active_groups_in_saved_order() {
        let catalog = vec![
            item("Match", "Sports", ItemKind::Live),
            item("Bulletin", "News", ItemKind::Live),
            item("Feature", "Films", ItemKind::Movie),
            item("Cartoon", "Kids", ItemKind::Live),
        ];
        let hidden = vec!["Kids".into()];
        let order = vec!["News".into(), "Sports".into(), "From another playlist".into()];
        let (indices, categories) = build_browse_index(
            &catalog,
            ItemKind::Live,
            false,
            "",
            &hidden,
            &order,
            TitleSort::None,
        );
        let names: Vec<&str> = categories.iter().map(|category| category.name.as_str()).collect();
        assert_eq!(names, vec!["News", "Sports"]);
        assert!(categories.iter().all(|category| category.count > 0));
        assert_eq!(catalog[indices[0]].title, "Bulletin");
        assert_eq!(catalog[indices[1]].title, "Match");
    }

    #[test]
    fn titles_order_by_date_rating_and_name_keeping_ties_in_place() {
        // (title, added, rating)
        let mut titles = vec![("banana", 0, 0), ("Apple", 300, 75), ("cherry", 100, 0), ("date", 300, 90)];
        let key = |title: &(&'static str, u64, u16)| (title.0, title.1, title.2);
        order_titles(&mut titles, TitleOrder::Latest, key);
        assert_eq!(titles.iter().map(|title| title.0).collect::<Vec<_>>(), ["Apple", "date", "cherry", "banana"]);
        order_titles(&mut titles, TitleOrder::Popular, key);
        assert_eq!(titles.iter().map(|title| title.0).collect::<Vec<_>>(), ["date", "Apple", "cherry", "banana"]);
        order_titles(&mut titles, TitleOrder::Az, key);
        assert_eq!(titles.iter().map(|title| title.0).collect::<Vec<_>>(), ["Apple", "banana", "cherry", "date"]);
        order_titles(&mut titles, TitleOrder::Za, key);
        assert_eq!(titles.iter().map(|title| title.0).collect::<Vec<_>>(), ["date", "cherry", "banana", "Apple"]);
    }


    #[test]
    fn categories_not_fetched_join_the_list_in_order() {
        let mut categories = vec![IndexedCategory { name: "Drama".into(), start: 0, count: 2, pending: false }];
        let pending = vec!["Action".to_string(), "Drama".to_string(), "Kids".to_string(), "Adult".to_string()];
        let order = vec!["Kids".to_string(), "Drama".to_string()];
        add_pending_categories(&mut categories, &pending, &["Adult".to_string()], &order, 2);
        let names: Vec<&str> = categories.iter().map(|category| category.name.as_str()).collect();
        assert_eq!(names, ["Kids", "Drama", "Action"]);
        assert!(categories[0].pending && !categories[1].pending);
        assert_eq!((categories[2].start, categories[2].count), (2, 0));
    }
}
