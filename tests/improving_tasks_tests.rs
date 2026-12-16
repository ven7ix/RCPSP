//! Задачи из `examples/instances/improving` подобраны так, чтобы `improve` на них заметно помогал.
//! Тест проверяет это для каждого файла и каждого планировщика: лучшая длительность после
//! улучшения строго меньше лучшей длительности среди всех стратегий без улучшения.

use std::path::Path;

use rcpsp::instance::load_instance_from_json;
use rcpsp::priority::SortStrategy;
use rcpsp::schedulers::{self, Scheduler};
use rcpsp::solver::DEFAULT_IMPROVE_ROUNDS;

fn best_durations(path: &Path, scheduler: &dyn Scheduler) -> (u32, u32) {
    let base = load_instance_from_json(path).unwrap();
    let mut best_before = u32::MAX;
    let mut best_after = u32::MAX;
    for &strategy in SortStrategy::all() {
        let mut schedule = base.clone();
        schedule.compute(scheduler, strategy).unwrap();
        let before = schedule.total_execute_time();
        schedule.improve(scheduler, DEFAULT_IMPROVE_ROUNDS).unwrap();
        assert!(schedule.total_execute_time() <= before, "{} {strategy:?}", path.display());
        best_before = best_before.min(before);
        best_after = best_after.min(schedule.total_execute_time());
    }
    (best_before, best_after)
}

#[test]
fn improve_beats_the_best_strategy_on_every_bundled_task() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/instances/improving");
    let mut checked = 0;
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "json") {
            continue;
        }
        for scheduler in schedulers::ALL {
            let (before, after) = best_durations(&path, scheduler);
            assert!(after < before, "{} {scheduler:?}: improved {after} is not better than {before}", path.display());
        }
        checked += 1;
    }
    assert_eq!(checked, 7);
}
