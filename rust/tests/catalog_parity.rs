//! Keep the old public page IDs resolvable even when titles or ordering evolve.
//! This fixture is linked into tests only. Windows releases do not load C# sources.
use std::collections::BTreeSet;
use x2zapret_rust::catalog::{find, module, search};

const WPF: &str = include_str!("../../src/Zapret.Client/Workspace/ToolCatalog.cs");

#[test]
fn legacy_pages_keep_their_search_terms_favorites_and_handlers() {
    let mut ids = BTreeSet::new();
    for row in WPF
        .lines()
        .map(str::trim)
        .filter(|s| s.starts_with("new(\""))
    {
        let quoted: Vec<_> = row.split('"').skip(1).step_by(2).collect();
        let [id, title, category, rest @ ..] = quoted.as_slice() else {
            panic!("Unexpected WPF catalog entry: {row}");
        };
        assert!(ids.insert(*id), "Duplicate legacy ID {id}");
        let entry = find(id).unwrap_or_else(|| panic!("Missing legacy page {id}"));
        assert_eq!(entry.category, *category, "{id}");
        let host = row
            .split_once("ToolHost.")
            .unwrap()
            .1
            .split([',', ')'])
            .next()
            .unwrap();
        assert_eq!(format!("{:?}", entry.host), host, "{id}");
        assert_eq!(
            module(id).is_some(),
            !matches!(host, "Page" | "Workspace"),
            "{id}"
        );
        for query in
            std::iter::once(*title).chain(rest.iter().flat_map(|words| words.split_whitespace()))
        {
            assert!(
                search(query, category, &[]).iter().any(|e| e.id == *id),
                "{id}: {query}"
            );
        }
        let favorite = search("", "Избранное", &[id.to_string()]);
        assert_eq!(favorite.len(), 1, "{id}");
        assert_eq!(favorite[0].id, *id);
    }
    assert_eq!(
        ids.len(),
        38,
        "WPF catalog changed, review all migrated routes"
    );
}
