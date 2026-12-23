//! Disambiguating display labels that would otherwise collide.
//!
//! Ported from Zed's `util` crate (`crates/util/src/disambiguate.rs`,
//! Apache-2.0 License, Copyright 2022-2025 Zed Industries, Inc.).
//! <https://github.com/zed-industries/zed>
//!
//! When several open documents share a file name (`src/main.rs` and
//! `tests/main.rs`), the tab titles need just enough path context to tell them
//! apart. [`compute_disambiguation_details`] finds the minimum detail level per
//! item so no two descriptions collide; [`disambiguate_paths`] applies it to
//! paths.

use std::collections::HashMap;
use std::hash::Hash;
use std::path::{Component, Path};

/// Computes the minimum detail level needed for each item so that no two items
/// share the same description.
///
/// Items whose descriptions are unique at level 0 stay at 0; items that collide
/// get their detail level incremented until either the collision is resolved or
/// increasing the level no longer changes the description (which prevents an
/// infinite loop for truly identical items).
///
/// `get_description` must return a sequence that eventually reaches a fixed
/// point where increasing `detail` no longer changes the output. Once an item
/// reaches its fixed point it is no longer checked for collisions.
pub fn compute_disambiguation_details<T, D>(
    items: &[T],
    get_description: impl Fn(&T, usize) -> D,
) -> Vec<usize>
where
    D: Eq + Hash + Clone,
{
    let mut details = vec![0usize; items.len()];
    let mut descriptions: HashMap<D, Vec<usize>> = HashMap::new();
    let mut current_descriptions: Vec<D> =
        items.iter().map(|item| get_description(item, 0)).collect();

    loop {
        let mut any_collisions = false;

        for (index, (item, &detail)) in items.iter().zip(&details).enumerate() {
            if detail > 0 {
                let new_description = get_description(item, detail);
                if new_description == current_descriptions[index] {
                    continue;
                }
                current_descriptions[index] = new_description;
            }
            descriptions
                .entry(current_descriptions[index].clone())
                .or_default()
                .push(index);
        }

        for (_, indices) in descriptions.drain() {
            if indices.len() > 1 {
                any_collisions = true;
                for index in indices {
                    details[index] += 1;
                }
            }
        }

        if !any_collisions {
            break;
        }
    }

    details
}

/// The last `detail + 1` normal components of `path`, joined with `/`
/// (`detail = 0` is just the file name).
pub fn path_suffix(path: &Path, detail: usize) -> String {
    let mut components: Vec<String> = path
        .components()
        .rev()
        .filter_map(|c| match c {
            Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
            _ => None,
        })
        .take(detail + 1)
        .collect();
    components.reverse();
    components.join("/")
}

/// For each path, the shortest suffix (file name, or more trailing components)
/// that is unique among `paths`.
pub fn disambiguate_paths(paths: &[&Path]) -> Vec<String> {
    let details = compute_disambiguation_details(paths, |path, detail| path_suffix(path, detail));
    paths
        .iter()
        .zip(details)
        .map(|(path, detail)| path_suffix(path, detail))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unique_descriptions_stay_at_level_zero() {
        let items = vec!["alpha", "beta", "gamma"];
        let details = compute_disambiguation_details(&items, |item, _| item.to_string());
        assert_eq!(details, vec![0, 0, 0]);
    }

    #[test]
    fn colliding_items_are_disambiguated() {
        let items = vec![("src/foo.rs", "foo.rs"), ("lib/foo.rs", "foo.rs")];
        let details = compute_disambiguation_details(&items, |item, detail| match detail {
            0 => item.1.to_string(),
            _ => item.0.to_string(),
        });
        assert_eq!(details, vec![1, 1]);
    }

    #[test]
    fn identical_items_terminate() {
        let items = vec!["same", "same", "same"];
        let details = compute_disambiguation_details(&items, |item, _| item.to_string());
        assert_eq!(details, vec![1, 1, 1]);
    }

    #[test]
    fn empty_input() {
        let items: Vec<&str> = vec![];
        let details = compute_disambiguation_details(&items, |item, _| item.to_string());
        assert!(details.is_empty());
    }

    #[test]
    fn paths_use_more_components_only_when_needed() {
        let paths = [
            Path::new("/home/u/code/zed"),
            Path::new("/home/u/code/roc"),
            Path::new("/home/u/code/worktrees/zed/focal-arrow/zed"),
        ];
        let labels = disambiguate_paths(&paths);
        assert_eq!(labels, vec!["code/zed", "roc", "focal-arrow/zed"]);
    }

    #[test]
    fn distinct_file_names_are_left_alone() {
        let paths = [Path::new("/a/foo.rs"), Path::new("/b/bar.rs")];
        assert_eq!(disambiguate_paths(&paths), vec!["foo.rs", "bar.rs"]);
    }
}
