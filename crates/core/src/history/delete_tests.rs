//! No byte of a deleted entry stays in any file.

use std::collections::BTreeSet;
use std::fs;

use dbased_commands::{HistoryId, HistoryQuery};
use tempfile::TempDir;

use super::HistoryStore;
use super::tests::{HOUR_MS, add, now_ms, store};

/// A repeatable stream of numbers, so a failure can be run again.
struct Random(u64);

impl Random {
    fn below(&mut self, bound: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % bound
    }
}

/// A text made of its own marker over and over, so any piece of it left behind is known.
/// Most are small; some fill a page and more.
fn marked_text(number: u64, random: &mut Random) -> String {
    let bytes = match random.below(10) {
        0..=5 => 20 + random.below(200),
        6 | 7 => 500 + random.below(3_500),
        _ => 4_000 + random.below(20_000),
    };
    let marker = format!("q{number:05}z");
    let copies = bytes / marker.len() as u64 + 2;
    format!("select '{}'", marker.repeat(copies as usize))
}

/// The numbers of every marker found in any file of the history.
fn numbers_in_files(directory: &TempDir) -> BTreeSet<u64> {
    let mut found = BTreeSet::new();
    for entry in fs::read_dir(directory.path().join("history")).unwrap() {
        let bytes = fs::read(entry.unwrap().path()).unwrap();
        for window in bytes.windows(7) {
            if window[0] != b'q' || window[6] != b'z' {
                continue;
            }
            let digits = std::str::from_utf8(&window[1..6]).ok();
            found.extend(digits.and_then(|digits| digits.parse::<u64>().ok()));
        }
    }
    found
}

async fn ids_by_number(store: &mut HistoryStore) -> Vec<(HistoryId, u64)> {
    let mut query = HistoryQuery::default();
    let mut ids = Vec::new();
    loop {
        let page = store.search(&query).await.unwrap();
        ids.extend(page.entries.iter().map(|entry| {
            let number = entry.sql[9..14].parse().unwrap();
            (entry.id, number)
        }));
        let Some(next) = page.next else { return ids };
        query.after = Some(next);
    }
}

/// Rounds of new texts, repeats that rewrite rows where they are and deletions at random, so
/// that pages split, merge and hand cells to each other.
async fn delete_at_random(seed: u64, rounds: u64, added: u64, deleted: usize) {
    let directory = TempDir::new().unwrap();
    let mut store = store(&directory);
    let mut random = Random(seed);
    let mut texts: Vec<(u64, String)> = Vec::new();
    let mut gone = BTreeSet::new();
    let start = now_ms() - HOUR_MS;
    let mut number = 0;
    for round in 0..rounds {
        for _ in 0..added {
            let text = marked_text(number, &mut random);
            add(&mut store, &text, start + number as i64).await;
            texts.push((number, text));
            number += 1;
        }
        for repeat in 0..added / 4 {
            let chosen = random.below(texts.len() as u64) as usize;
            let later = start + (number + repeat) as i64;
            add(&mut store, &texts[chosen].1, later).await;
        }
        let ids = ids_by_number(&mut store).await;
        for step in 0..deleted {
            if texts.is_empty() {
                break;
            }
            let chosen = random.below(texts.len() as u64) as usize;
            let (doomed, _) = texts.swap_remove(chosen);
            let (id, _) = ids.iter().find(|(_, number)| *number == doomed).unwrap();
            store.delete(*id).await.unwrap();
            gone.insert(doomed);
            // @NOTE: now and then, as each look reads every file.
            if step % 10 == 0 || step + 1 == deleted {
                let left: Vec<u64> = numbers_in_files(&directory)
                    .intersection(&gone)
                    .copied()
                    .collect();
                assert!(left.is_empty(), "seed {seed} round {round}: {left:?}");
            }
        }
    }
    // @NOTE: proof that the search for markers finds what is there.
    let found = numbers_in_files(&directory);
    assert!(texts.iter().all(|(number, _)| found.contains(number)));
}

#[tokio::test]
async fn deleted_texts_are_in_no_file() {
    delete_at_random(1, 4, 80, 60).await;
    // @NOTE: left a byte behind before deleting rebuilt the file.
    delete_at_random(2, 2, 150, 130).await;
}

/// Far more deletions, each looked at; run after changing how the file is written.
#[tokio::test]
#[ignore = "slow"]
async fn many_random_deletions_leave_no_byte() {
    for seed in 2..12 {
        delete_at_random(seed, 12, 150, 130).await;
    }
}
