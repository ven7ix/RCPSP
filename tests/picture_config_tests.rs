//! Картинки «обратное расписание» должны показывать то же, что делает `improve_with`:
//! обратный проход обязан учитывать `ImproveConfig::backward`.

use std::path::Path;

use rcpsp::improvement::ImproveConfig;
use rcpsp::instance::load_instance_from_json;
use rcpsp::priority::{SortStrategy, Tiebreak};
use rcpsp::schedule::Schedule;
use rcpsp::schedulers;
use rcpsp::solver::DEFAULT_IMPROVE_ROUNDS;
use rcpsp::time::Span;

const TIEBREAKS: [Tiebreak; 5] = [Tiebreak::None, Tiebreak::PreviousStart, Tiebreak::DueTime, Tiebreak::Priority, Tiebreak::OperationDueDate];

fn spans(schedule: &Schedule) -> Vec<Option<Span>> {
    schedule.operations.iter().map(|op| op.scheduled_span).collect()
}

#[test]
fn right_justified_follows_the_improve_config() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/instances/improving");
    let (mut compared, mut differing) = (0, 0);

    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|ext| ext != "json") {
            continue;
        }
        let base = load_instance_from_json(&path).unwrap();
        for scheduler in schedulers::ALL {
            for &strategy in SortStrategy::all() {
                let mut schedule = base.clone();
                schedule.compute(scheduler, strategy).unwrap();

                // Без настроек картинка совпадает с настройками по умолчанию.
                let default = ImproveConfig::default();
                assert_eq!(spans(&schedule.right_justified(scheduler).unwrap()), spans(&schedule.right_justified_with(scheduler, &default).unwrap()));

                for backward in TIEBREAKS {
                    let config = ImproveConfig { max_rounds: DEFAULT_IMPROVE_ROUNDS, backward, forward: default.forward };
                    let picture = schedule.right_justified_with(scheduler, &config).unwrap();
                    compared += 1;
                    if spans(&picture) != spans(&schedule.right_justified_with(scheduler, &default).unwrap()) {
                        differing += 1;
                    }
                }
            }
        }
    }

    assert!(compared > 0);
    assert!(differing > 0, "no tie-break changed the backward schedule: the config is ignored by the pictures");
}
