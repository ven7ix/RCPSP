//! Примеры из `examples/instances/multi_group`: несколько групп разного размера, у одного из них —
//! ограничение раннего старта партии.

use std::path::Path;

use rcpsp::instance::load_instance_from_json;
use rcpsp::priority::SortStrategy;
use rcpsp::schedulers;
use rcpsp::solver::DEFAULT_IMPROVE_ROUNDS;

fn dir() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/instances/multi_group")
}

#[test]
fn examples_have_distinct_resource_groups_and_improve_helps() {
    let mut checked = 0;
    for entry in std::fs::read_dir(dir()).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|ext| ext != "json") {
            continue;
        }
        let base = load_instance_from_json(&path).unwrap();
        let sizes = base.to_instance().resource_groups;
        assert!(sizes.len() >= 3, "{}: expected several resource groups", path.display());
        assert!(sizes.iter().any(|&s| s != sizes[0]), "{}: groups must differ in size", path.display());

        for scheduler in schedulers::ALL {
            let (mut best_before, mut best_after) = (u32::MAX, u32::MAX);
            for &strategy in SortStrategy::all() {
                let mut schedule = base.clone();
                schedule.compute(scheduler, strategy).unwrap();
                best_before = best_before.min(schedule.total_execute_time());
                schedule.improve(scheduler, DEFAULT_IMPROVE_ROUNDS).unwrap();
                for op in &schedule.operations {
                    let start = op.scheduled_span.unwrap().start;
                    assert!(start >= schedule.batches[op.assigned_batch_id].start_time, "{}: operation {} starts before its batch", path.display(), op.id);
                }
                best_after = best_after.min(schedule.total_execute_time());
            }
            assert!(best_after < best_before, "{} {}: improve must help ({best_before} → {best_after})", path.display(), scheduler.name());
        }
        checked += 1;
    }
    assert_eq!(checked, 4);
}

#[test]
fn early_start_example_is_constrained_by_the_batch_start() {
    let base = load_instance_from_json(&dir().join("small_2_early_start.json")).unwrap();
    assert!(base.batches.iter().any(|b| b.start_time > 0), "one batch must have an early-start limit");

    let best = |schedule: &rcpsp::schedule::Schedule| {
        let mut best = u32::MAX;
        for scheduler in schedulers::ALL {
            for &strategy in SortStrategy::all() {
                let mut candidate = schedule.clone();
                candidate.compute_improved(scheduler, strategy, DEFAULT_IMPROVE_ROUNDS).unwrap();
                best = best.min(candidate.total_execute_time());
            }
        }
        best
    };
    let mut relaxed = base.clone();
    for batch in &mut relaxed.batches {
        batch.start_time = 0;
    }
    assert!(best(&relaxed) < best(&base), "without the early-start limit the schedule should be shorter");
}
