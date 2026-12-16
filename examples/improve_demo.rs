//! Наглядные примеры работы `Schedule::improve`.
//!
//! Запуск: `cargo run --example improve_demo`
//! Чтобы заодно сохранить диаграммы Ганта в SVG: `cargo run --example improve_demo -- <папка>`.
//!
//! Задачи лежат в `examples/instances/*.json` (формат описан в модуле `rcpsp::instance`): их можно
//! править или запускать лидерборд на них: `cargo run -- --instance examples/instances/a_two_machines.json`.
//! Срок партии в каждой задаче равен оптимальной длительности, поэтому опоздание показывает,
//! насколько расписание хуже оптимума.
//!
//! В каждом примере расписание сначала строится обычным алгоритмом (Serial или Parallel),
//! затем улучшается одним двусторонним проходом. Диаграмма показывает ресурсы построчно:
//! буква — операция, точка — ресурс свободен.

use rcpsp::instance::Instance;
use rcpsp::priority::SortStrategy;
use rcpsp::schedule::Schedule;
use rcpsp::schedulers::{ParallelScheduler, Scheduler, SerialScheduler};
use rcpsp::time::Time;

/// Маленькая задача из JSON-файла: имена операций — по одной букве, ресурсы — группы одинаковых машин.
struct Scenario {
    title: &'static str,
    story: &'static str,
    /// Содержимое файла из `examples/instances`.
    instance_json: &'static str,
    strategy: SortStrategy,
    /// Ожидаемые длительности (до, после) для Serial и Parallel — проверяются в конце.
    expected_serial: (Time, Time),
    expected_parallel: (Time, Time),
}

const SCENARIOS: [Scenario; 3] = [
    Scenario {
        title: "A. Цепочка стартует слишком поздно",
        story: "Две одинаковые машины, четыре операции по 4. Нужно выполнить C, затем D. Алгоритм\n\
                берёт операции в порядке номеров: A и B занимают обе машины, цепочка C → D начинается\n\
                только в 4. Улучшение ставит C рано, а независимые A и B подстраивает вокруг цепочки.",
        instance_json: include_str!("instances/a_two_machines.json"),
        strategy: SortStrategy::ShortestDurationFirst,
        expected_serial: (12, 8),
        expected_parallel: (12, 8),
    },
    Scenario {
        title: "B. Операция с запасом мешает критической цепочке",
        story: "Операция X ни от чего не зависит и стоит на машине M0 первой, хотя могла бы подождать.\n\
                Цепочка a → b (a на M0, b на M1) из-за этого стартует в 3. Обратный проход выясняет,\n\
                что X можно сдвинуть в конец, и прямой проход отдаёт начало цепочке.",
        instance_json: include_str!("instances/b_slack_blocker.json"),
        strategy: SortStrategy::LongestDurationFirst,
        expected_serial: (9, 6),
        expected_parallel: (9, 6),
    },
    Scenario {
        title: "C. Когда нужно подержать ресурс свободным (Serial помогает, Parallel нет)",
        story: "Цепочка P → Y → Z, где Y стоит на машине M0, а X (длинная, независимая) тоже на M0.\n\
                В момент 0 операция Y ещё недоступна, и Parallel сразу отдаёт M0 операции X: он не\n\
                умеет держать ресурс свободным ради будущей Y. Serial после улучшения ставит X\n\
                после Y. Поэтому Parallel остаётся на 16, а Serial улучшается до 12.",
        instance_json: include_str!("instances/c_idle_resource.json"),
        strategy: SortStrategy::LongestDurationFirst,
        expected_serial: (16, 12),
        expected_parallel: (16, 16),
    },
];

fn load(scenario: &Scenario) -> (Instance, Schedule) {
    let instance = Instance::from_json(scenario.instance_json).unwrap();
    let schedule = instance.to_schedule().unwrap();
    (instance, schedule)
}

/// Имя операции для диаграммы: первая буква `name` или номер, если имени нет.
fn label(instance: &Instance, op: usize) -> char {
    instance.operations[op]
        .name
        .as_deref()
        .and_then(|name| name.chars().next())
        .unwrap_or_else(|| char::from_digit((op % 10) as u32, 10).unwrap())
}

/// Текстовая диаграмма: линейка времени и по строке на каждый ресурс.
fn chart(schedule: &Schedule, instance: &Instance) -> String {
    let horizon = schedule.total_execute_time() as usize;
    let mut text = String::new();

    text.push_str("          ");
    text.push_str(&(0..horizon).map(|t| char::from_digit((t % 10) as u32, 10).unwrap()).collect::<String>());
    text.push('\n');

    for (group, &size) in instance.resource_groups.iter().enumerate() {
        for resource in 0..size {
            let mut row = vec!['.'; horizon];
            for (index, op) in schedule.operations.iter().enumerate() {
                if op.assigned_resource_group_id == group && op.assigned_resource_id == Some(resource) {
                    let span = op.scheduled_span.unwrap();
                    row[span.start as usize..span.end as usize].fill(label(instance, index));
                }
            }
            text.push_str(&format!("  M{group}.{resource}    {}\n", row.into_iter().collect::<String>()));
        }
    }
    text
}

fn run(scenario: &Scenario, scheduler: &'static dyn Scheduler, expected: (Time, Time), svg_dir: Option<&str>) {
    let (instance, mut schedule) = load(scenario);
    schedule.compute(scheduler, scenario.strategy).unwrap();
    let before = schedule.total_execute_time();
    println!("{} ({:?}): до улучшения — длительность {before}, опоздание партии {}", scheduler.name(), scenario.strategy, schedule.total_tardiness());
    print!("{}", chart(&schedule, &instance));
    save_svg(&schedule, svg_dir, scenario, scheduler, "before");

    let passes = schedule.improve(scheduler, 10).unwrap();
    let after = schedule.total_execute_time();
    if passes == 0 {
        println!("{}: улучшение ничего не изменило, длительность {after}", scheduler.name());
    } else {
        println!("{}: после улучшения — длительность {after}, опоздание партии {} (принято проходов: {passes})", scheduler.name(), schedule.total_tardiness());
        print!("{}", chart(&schedule, &instance));
        save_svg(&schedule, svg_dir, scenario, scheduler, "after");
    }
    println!();

    assert_eq!((before, after), expected, "{} / {}", scenario.title, scheduler.name());
}

fn save_svg(schedule: &Schedule, dir: Option<&str>, scenario: &Scenario, scheduler: &dyn Scheduler, stage: &str) {
    let Some(dir) = dir else { return };
    let letter = scenario.title.chars().next().unwrap().to_ascii_lowercase();
    let file = format!("{dir}/demo_{letter}_{}_{stage}.svg", scheduler.name().to_lowercase());
    std::fs::create_dir_all(dir).unwrap();
    schedule.save_svg(&file, &format!("{} — {stage}", scenario.title)).unwrap();
    println!("  диаграмма сохранена: {file}");
}

fn main() {
    let svg_dir = std::env::args().nth(1);
    let svg_dir = svg_dir.as_deref();

    for scenario in &SCENARIOS {
        println!("=== {} ===", scenario.title);
        println!("{}\n", scenario.story);
        run(scenario, &SerialScheduler, scenario.expected_serial, svg_dir);
        run(scenario, &ParallelScheduler, scenario.expected_parallel, svg_dir);
    }
}
