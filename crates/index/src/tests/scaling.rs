//! A per-file operation must cost the same in a big project as in a small one.
//!
//! This is the shape of the worst performance bug this project has had: `remove_file` scanned every
//! catalog table on every ingest, so bootstrap was quadratic while looking like a loop over files.
//! It cost 1.4 s on a real checkout and was invisible until a batch of 137 files was added at the
//! front of the queue.
//!
//! What makes it catchable is measuring the *same* operation against two project sizes. Absolute
//! timings in a test suite measure the machine and fail on a busy one; a ratio between two
//! measurements taken seconds apart on the same machine measures the algorithm.

use std::time::{Duration, Instant};

use phrost_model::{FileId, SourceOrigin};

use crate::ProjectSkeleton;

/// Classes in the smaller project, and in the larger one.
///
/// Sized so the catalog is big enough for an accidental scan of it to dominate, while the files
/// stay cheap to parse -- the point is to measure index work, and parse cost is the same in both
/// runs only in absolute terms, so any of it in the sample dilutes the signal.
const SMALL: usize = 2_000;
const LARGE: usize = 8_000;

/// Classes per generated file, to reach that many with few files to parse.
const PER_FILE: usize = 50;

/// How many times the probe file is re-indexed per batch, and how many batches each project gets.
///
/// Many short batches rather than one long one, alternating between the two projects, and the
/// cheapest batch of each is what counts. Interference on a shared machine only ever *adds* time --
/// a preempted thread, a neighbouring test's burst -- so the minimum is the estimate it cannot
/// inflate, and alternating means a slow stretch lands on both sides instead of on whichever
/// project happened to be measured second. A scan of the project is not interference: it is in
/// every batch, the cheapest included.
///
/// Measured before this: one window of 200 per project, averaged, and CI read 1.87x on an
/// unchanged index while nextest ran `edit_fuzz` beside it -- 46 us against 86 us, where the same
/// tree measured 0.92-1.07x ten times running alone.
const REPEATS: u32 = 20;
const ROUNDS: u32 = 15;

/// How much a per-file operation may slow down when the project grows fourfold.
///
/// Calibrated by injecting the bug: a constant-per-file index measures 0.96--1.01x across runs,
/// and re-adding a scan of the catalog inside `retract` measures 2.3x. The threshold sits between
/// those, far enough from 1.0 to absorb a loaded machine and low enough to catch a scan milder than
/// the one that shipped. Re-taken with the batches above: 1.00--1.02x alone, 0.90--1.25x with every
/// core busy, and a scan of every file's classes inside `retract` -- milder than the catalog scan
/// -- 1.82--1.87x on every run.
const MAX_GROWTH: f64 = 1.5;

#[test]
fn re_indexing_one_file_does_not_get_slower_as_the_project_grows() {
    let mut small = Project::holding(SMALL);
    let mut large = Project::holding(LARGE);

    // Warm up first: the first batch pays for allocator growth and for interning the names both
    // projects share, and charging that to whichever project happened to go first would be
    // measuring the order of the test.
    small.reindex_batch();
    large.reindex_batch();

    let (mut small_best, mut large_best) = (Duration::MAX, Duration::MAX);
    for _ in 0..ROUNDS {
        small_best = small_best.min(small.reindex_batch());
        large_best = large_best.min(large.reindex_batch());
    }

    let growth = large_best.as_secs_f64() / small_best.as_secs_f64();
    println!("small {small_best:?}  large {large_best:?}  growth {growth:.2}x");
    assert!(
        growth < MAX_GROWTH,
        "re-indexing one file cost {small_best:?} in a {SMALL}-class project and {large_best:?} \
         in a {LARGE}-class one ({growth:.2}x). A per-file operation is scanning the whole project."
    );
}

/// A project of filler classes and the one small file re-indexed in it.
struct Project {
    skeleton: ProjectSkeleton,
    probe: FileId,
}

impl Project {
    /// A ready project holding `classes` classes.
    fn holding(classes: usize) -> Self {
        let mut skeleton = ProjectSkeleton::new();
        skeleton.set_root("/fixture");

        let chunks = classes.div_ceil(PER_FILE);
        for chunk in 0..chunks {
            let path = format!("/fixture/filler_{chunk}.php");
            skeleton.ingest(
                FileId::from_raw(u32::try_from(chunk).expect("a fixture-sized project")),
                path.as_ref(),
                SourceOrigin::User,
                &filler(chunk, PER_FILE),
            );
        }
        skeleton.mark_ready();

        let probe = FileId::from_raw(u32::try_from(chunks).expect("a fixture-sized project"));
        Self { skeleton, probe }
    }

    /// Average cost of re-indexing the probe file over one batch, the way a keystroke does it.
    ///
    /// Deliberately tiny: what is being measured is what the index does around the parse, not the
    /// parse.
    fn reindex_batch(&mut self) -> Duration {
        let path = std::path::Path::new("/fixture/probe.php");
        let text = "<?php\nnamespace Probe;\nclass Probe { public function run(): void {} }\n";

        let started = Instant::now();
        for _ in 0..REPEATS {
            self.skeleton
                .ingest(self.probe, path, SourceOrigin::User, text);
        }
        started.elapsed() / REPEATS
    }
}

/// A file declaring `count` distinct classes, to fill the catalog cheaply.
fn filler(chunk: usize, count: usize) -> String {
    let mut text = format!("<?php\nnamespace Filler{chunk};\n");
    for index in 0..count {
        text.push_str(&format!(
            "class Filler{index} {{ public function run(): void {{}} }}\n"
        ));
    }
    text
}
