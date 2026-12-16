use std::path::Path;

use rcpsp::instance::{Instance, load_instance_from_json, save_instance_to_json};
use rcpsp::priority::SortStrategy;
use rcpsp::schedule::Schedule;
use rcpsp::schedule_generator::{GenerationConfig, generate_schedule};
use rcpsp::schedulers;

fn spans(schedule: &Schedule) -> Vec<Option<rcpsp::time::Span>> {
    schedule
        .operations
        .iter()
        .map(|op| op.scheduled_span)
        .collect()
}

#[test]
fn generated_task_survives_a_save_and_load_round_trip() {
    let config = GenerationConfig { resource_group_sizes: vec![2, 1, 3], operation_chains_count: 15, min_opearions_per_chain: 3, max_opearions_per_chain: 8, batch_count: 4, max_batch_priority: 5, max_batch_start_time: 10, batch_due_time_factor: 0.6, extra_precedence_probability: 0.3, random_seed: 7, ..GenerationConfig::default() };
    let original = generate_schedule(&config);

    let path = std::env::temp_dir().join("rcpsp_round_trip_instance.json");
    save_instance_to_json(&original, &path).unwrap();
    let loaded = load_instance_from_json(&path).unwrap();
    std::fs::remove_file(&path).ok();

    assert_eq!(loaded.to_instance(), original.to_instance());
    for algorithm in schedulers::ALL {
        for &strategy in SortStrategy::all() {
            let (mut a, mut b) = (original.clone(), loaded.clone());
            a.compute(algorithm, strategy).unwrap();
            b.compute(algorithm, strategy).unwrap();
            assert_eq!(spans(&a), spans(&b), "{algorithm:?} {strategy:?}");
        }
    }
}

#[test]
fn optional_fields_have_defaults() {
    let json = r#"{
        "resource_groups": [1],
        "batches": [{}],
        "operations": [{"duration": 2, "batch": 0, "group": 0}]
    }"#;
    let schedule = Instance::from_json(json).unwrap().to_schedule().unwrap();
    assert_eq!(schedule.operations.len(), 1);
    assert_eq!(schedule.batches[0].start_time, 0);
    assert!(schedule.operations[0].predecessor_ids.is_empty());
}

#[test]
fn invalid_tasks_are_rejected_with_a_clear_message() {
    let broken = |operations: &str, precedences: &str, batches: &str| {
        let json = format!(r#"{{"resource_groups": [1], "batches": {batches}, "operations": {operations}, "precedences": {precedences}}}"#);
        Instance::from_json(&json).and_then(|i| i.to_schedule()).err().unwrap_or_default()
    };
    let op = r#"[{"duration": 1, "batch": 0, "group": 0}]"#;

    assert!(broken(r#"[{"duration": 1, "batch": 3, "group": 0}]"#, "[]", "[{}]").contains("batch 3"));
    assert!(broken(r#"[{"duration": 1, "batch": 0, "group": 2}]"#, "[]", "[{}]").contains("resource group 2"));
    assert!(broken(op, "[[0, 5]]", "[{}]").contains("does not exist"));
    assert!(broken(op, "[[0, 0]]", "[{}]").contains("itself"));
    assert!(broken(op, "[]", "[]").contains("no batches"));
    assert!(broken("[{\"duration\": \"x\"}]", "[]", "[{}]").contains("invalid instance JSON"));
}

#[test]
fn bundled_example_tasks_load_and_can_be_improved() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/instances");
    let mut loaded = 0;
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "json") {
            let mut schedule = load_instance_from_json(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            schedule.compute(&schedulers::SerialScheduler, SortStrategy::LongestDurationFirst).unwrap();
            let before = schedule.quality();
            schedule.improve(&schedulers::SerialScheduler, 10).unwrap();
            assert!(schedule.quality() <= before, "{}", path.display());
            loaded += 1;
        }
    }
    assert_eq!(loaded, 3);
}
