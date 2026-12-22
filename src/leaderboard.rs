//! Сравнение стратегий и алгоритмов на множестве сидов: чем лучше расписание, тем выше место.

use std::fs::File;
use std::fmt::Write as _;
use std::io::{BufWriter, Write};
use std::path::Path;

use crate::charts::{BLUE, BarChart, DARK_BLUE, DARK_GREEN, GREEN, Series};
use crate::improvement::ImproveConfig;
use crate::output::RunOutput;
use crate::priority::SortStrategy;
use crate::schedule::Schedule;
use crate::schedule_generator::{GenerationConfig, generate_schedule};
use crate::schedulers::{self, ParallelScheduler, Scheduler, SerialScheduler};
use crate::solver::DEFAULT_IMPROVE_ROUNDS;
use crate::task_view::save_problem_files;
use crate::time::Time;

/// Что именно сравнивается в лидерборде: алгоритм с улучшением или без.
#[derive(Clone, Copy)]
struct Mode {
    scheduler: &'static dyn Scheduler,
    improve_rounds: usize,
}

impl Mode {
    const ALL: [Mode; 4] = [Mode { scheduler: &SerialScheduler, improve_rounds: 0 }, Mode { scheduler: &ParallelScheduler, improve_rounds: 0 }, Mode { scheduler: &SerialScheduler, improve_rounds: DEFAULT_IMPROVE_ROUNDS }, Mode { scheduler: &ParallelScheduler, improve_rounds: DEFAULT_IMPROVE_ROUNDS }];

    fn label(&self) -> String {
        let suffix = if self.improve_rounds > 0 { "Improved" } else { "" };
        format!("{}{suffix}", self.scheduler.name())
    }

    fn suffix(&self) -> String {
        let improved = if self.improve_rounds > 0 { "_improved" } else { "" };
        format!("{}{improved}", self.scheduler.name()).to_lowercase()
    }

    fn file_name(&self) -> String {
        format!("leaderboard_{}.txt", self.suffix())
    }
}

/// Показатели одного построенного расписания.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Outcome {
    time: Time,
    /// Суммарное опоздание партий.
    total_tardiness: u64,
    /// Наибольшее опоздание среди партий.
    max_tardiness: Time,
    /// Сколько партий закончилось не позже срока и сколько их всего.
    on_time_batches: usize,
    batches: usize,
}

impl Outcome {
    fn of(schedule: &Schedule) -> Self {
        let tardiness = schedule.batch_tardiness();
        Self {
            time: schedule.total_execute_time(),
            total_tardiness: schedule.total_tardiness(),
            max_tardiness: schedule.max_tardiness(),
            on_time_batches: tardiness.iter().filter(|&&t| t == 0).count(),
            batches: tardiness.len(),
        }
    }
}

struct StrategyStats {
    strategy: SortStrategy,
    total_time: u64,
    total_tardiness: u64,
    max_tardiness: u64,
    on_time_batches: usize,
    batches: usize,
    /// Сумма мест по всем запускам (меньше — лучше).
    rank_sum: usize,
    run_count: usize,
}

impl StrategyStats {
    fn new(strategy: SortStrategy) -> Self {
        Self { strategy, total_time: 0, total_tardiness: 0, max_tardiness: 0, on_time_batches: 0, batches: 0, rank_sum: 0, run_count: 0 }
    }

    fn average(&self, sum: u64) -> f64 {
        if self.run_count == 0 { 0.0 } else { sum as f64 / self.run_count as f64 }
    }

    fn avg_time(&self) -> f64 {
        self.average(self.total_time)
    }

    /// Среднее по запускам суммарное опоздание партий.
    fn avg_total_tardiness(&self) -> f64 {
        self.average(self.total_tardiness)
    }

    /// Среднее по запускам наибольшее опоздание партии.
    fn avg_max_tardiness(&self) -> f64 {
        self.average(self.max_tardiness)
    }

    /// Доля партий (в процентах), закончившихся не позже срока, по всем запускам.
    fn on_time_percent(&self) -> f64 {
        if self.batches == 0 { 0.0 } else { 100.0 * self.on_time_batches as f64 / self.batches as f64 }
    }
}

/// Лидерборд на случайных задачах, сгенерированных по `config` для каждого сида.
pub fn run_leaderboard(config: &GenerationConfig, out: &RunOutput) {
    let seeds = config.random_seed..config.random_seed + config.seed_count;
    let schedules = seeds.map(|seed| {
        let mut seeded_config = config.clone();
        seeded_config.random_seed = seed;
        let mut schedule = generate_schedule(&seeded_config);
        schedule.random_seed = seed; // воспроизводимая стратегия Random
        (seed, schedule)
    });

    let mut example = generate_schedule(config);
    example.random_seed = config.random_seed;
    let example_label = format!("первая задача серии, сид {}", config.random_seed);
    run_on_schedules(schedules, config.seed_count as usize, &example, &example_label, out);
}

/// Лидерборд на одной заданной задаче (например, загруженной из JSON): одно расписание на стратегию.
pub fn run_leaderboard_for_instance(schedule: &Schedule, out: &RunOutput) {
    let seed = schedule.random_seed;
    run_on_schedules(std::iter::once((seed, schedule.clone())), 1, schedule, "", out);
}

/// Общая часть: прогоняет все режимы и стратегии на каждой задаче, сохраняет лидерборды
/// и диаграммы лучших расписаний для `example` в `out.solution_dir`, а условие `example` — в `out.problem_dir`.
fn run_on_schedules(schedules: impl Iterator<Item = (u64, Schedule)>, total: usize, example: &Schedule, example_label: &str, out: &RunOutput) {
    // Статистика по каждому режиму; порядок совпадает с `Mode::ALL`.
    let mut stats: Vec<Vec<StrategyStats>> = Mode::ALL
        .iter()
        .map(|_| {
            SortStrategy::all()
                .iter()
                .map(|&strategy| StrategyStats::new(strategy))
                .collect()
        })
        .collect();

    for (index, (seed, base_schedule)) in schedules.enumerate() {
        println!("Seed {:>4}/{total} ", index + 1);

        for (mode, mode_stats) in Mode::ALL.iter().zip(&mut stats) {
            match run_seed(&base_schedule, *mode) {
                Ok(outcomes) => accumulate(&outcomes, mode_stats),
                // Сид пропускается целиком, чтобы сбой не искажал места остальных стратегий.
                Err(e) => eprintln!("Seed {seed}: {} failed: {e}", mode.label()),
            }
        }
    }

    for (mode, mode_stats) in Mode::ALL.iter().zip(&mut stats) {
        let path = out.solution_dir.join(mode.file_name());
        if let Err(e) = save_leaderboard_to_file(&path, &mode.label(), &out.description, mode_stats) {
            eprintln!("Failed to save leaderboard {}: {e}", path.display());
        }
    }

    save_charts(&stats, out);
    save_example_schedules(example, example_label, &ImproveConfig::default(), out);
    save_problem_files(example, out, example_label);
}

/// Папка внутри `solution` с диаграммами лидербордов.
const CHARTS_DIR: &str = "charts";

/// Показатель лидерборда, который рисуется отдельной диаграммой.
struct Metric {
    file: &'static str,
    label: &'static str,
    decimals: usize,
    value: fn(&StrategyStats) -> f64,
    /// Места раздаются внутри одного режима, поэтому сравнивать режимы друг с другом по ним нельзя.
    comparable_between_modes: bool,
}

const METRICS: [Metric; 4] = [
    Metric { file: "total_points", label: "Total points (меньше – лучше)", decimals: 0, value: |s| s.rank_sum as f64, comparable_between_modes: false },
    Metric { file: "avg_time", label: "Время (меньше – лучше)", decimals: 1, value: StrategyStats::avg_time, comparable_between_modes: true },
    Metric { file: "on_time_percent", label: "Процент партий, завершенных в срок (больше – лучше)", decimals: 1, value: StrategyStats::on_time_percent, comparable_between_modes: true },
    Metric { file: "max_tardiness", label: "Максимальное опоздание (меньше – лучше)", decimals: 1, value: StrategyStats::avg_max_tardiness, comparable_between_modes: true },
];

/// Диаграммы лидербордов: для каждого показателя — Serial против Parallel без улучшения и с ним,
/// а для сравнимых между режимами показателей ещё и все четыре режима на одной диаграмме.
/// Строки идут в порядке мест первого режима (Serial).
fn save_charts(stats: &[Vec<StrategyStats>], out: &RunOutput) {
    let dir = out.solution_dir.join(CHARTS_DIR);
    if let Err(e) = std::fs::create_dir_all(&dir) {
        eprintln!("Failed to create {}: {e}", dir.display());
        return;
    }
    let order: Vec<SortStrategy> = {
        let mut first: Vec<&StrategyStats> = stats[0].iter().collect();
        first.sort_by(|a, b| a.rank_sum.cmp(&b.rank_sum).then_with(|| a.avg_time().total_cmp(&b.avg_time())));
        first.iter().map(|s| s.strategy).collect()
    };
    let series_of = |mode_index: usize, name: String, color: &'static str, metric: &Metric| Series {
        name,
        color,
        values: order
            .iter()
            .filter_map(|&strategy| stats[mode_index].iter().find(|s| s.strategy == strategy))
            .map(metric.value)
            .collect(),
    };
    // Индексы режимов в `Mode::ALL`: 0 Serial, 1 Parallel, 2 SerialImproved, 3 ParallelImproved.
    let (serial, parallel, serial_improved, parallel_improved) = (0, 1, 2, 3);

    let mut saved = 0;
    for metric in &METRICS {
        let mut charts = vec![
            (format!("{}.svg", metric.file), vec![(serial, GREEN), (parallel, BLUE)]),
            (format!("{}_improved.svg", metric.file), vec![(serial_improved, GREEN), (parallel_improved, BLUE)]),
        ];
        if metric.comparable_between_modes {
            charts.push((format!("{}_comparison.svg", metric.file), vec![(serial, GREEN), (serial_improved, DARK_GREEN), (parallel, BLUE), (parallel_improved, DARK_BLUE)]));
        }
        for (file, modes) in charts {
            let chart = BarChart {
                rows: order.iter().map(|s| format!("{s:?}")).collect(),
                series: modes.iter().map(|&(mode, color)| series_of(mode, Mode::ALL[mode].label(), color, metric)).collect(),
                value_label: metric.label.to_string(),
                category_label: "Стратегия сортировки".to_string(),
                decimals: metric.decimals,
            };
            match chart.save_svg(dir.join(&file)) {
                Ok(()) => saved += 1,
                Err(e) => eprintln!("Failed to save chart {file}: {e}"),
            }
        }
    }
    println!("{saved} charts saved to {}", dir.display());
}

/// Для каждого алгоритма и каждой стратегии строит расписание, улучшает его и сохраняет картинку
/// «до / после» на общей шкале времени. Заодно пишет `index.html` со ссылками и сводкой.
fn save_example_schedules(base_schedule: &Schedule, label: &str, config: &ImproveConfig, out: &RunOutput) {
    let dir = out.solution_dir.join(SCHEDULES_DIR);
    if let Err(e) = std::fs::create_dir_all(&dir) {
        eprintln!("Failed to create {}: {e}", dir.display());
        return;
    }
    let suffix = if label.is_empty() { String::new() } else { format!(", {label}") };
    let mut rows = Vec::new();

    for scheduler in schedulers::ALL {
        // Картинки каждого алгоритма лежат в своей папке: schedules/serial, schedules/parallel.
        let scheduler_folder = scheduler.name().to_lowercase();
        let scheduler_dir = dir.join(&scheduler_folder);
        if let Err(e) = std::fs::create_dir_all(&scheduler_dir) {
            eprintln!("Failed to create {}: {e}", scheduler_dir.display());
            continue;
        }
        for &strategy in SortStrategy::all() {
            let mut before = base_schedule.clone();
            if let Err(e) = before.compute(scheduler, strategy) {
                eprintln!("{} with strategy {strategy:?} failed: {e}, image skipped", scheduler.name());
                continue;
            }
            let mut after = before.clone();
            let accepted = match after.improve_with(scheduler, config) {
                Ok(accepted) => accepted,
                Err(e) => {
                    eprintln!("{} with strategy {strategy:?}: improve failed: {e}", scheduler.name());
                    continue;
                }
            };
            let backward = match before.right_justified_with(scheduler, config) {
                Ok(backward) => backward,
                Err(e) => {
                    eprintln!("{} with strategy {strategy:?}: backward pass failed: {e}", scheduler.name());
                    continue;
                }
            };
            // Ссылка относительно schedules/ (для index.html), в самой папке алгоритма — только стратегия.
            let file = format!("{scheduler_folder}/{strategy:?}.svg");
            let title = format!("{}, стратегия {strategy:?}, задача {}{suffix}. Разрешение ничьих: обратная {:?}, прямая {:?}", scheduler.name(), out.task_name, config.backward, config.forward);
            let path = scheduler_dir.join(format!("{strategy:?}.svg"));
            match before.save_comparison_svg(&backward, &after, &path, &title) {
                Ok(()) => rows.push(ComparisonRow { scheduler: scheduler.name(), strategy, file, accepted, before: Outcome::of(&before), after: Outcome::of(&after) }),
                Err(e) => eprintln!("Failed to save schedule image {}: {e}", path.display()),
            }
        }
    }

    println!("{} before/after images saved to {}", rows.len(), dir.display());
    let index = dir.join("index.html");
    if let Err(e) = std::fs::write(&index, render_comparison_index(&out.task_name, &rows)) {
        eprintln!("Failed to save {}: {e}", index.display());
    }
}

/// Папка внутри `solution`, где лежат картинки «до / после»: `serial/`, `parallel/` и `index.html`.
const SCHEDULES_DIR: &str = "schedules";

/// Строка сводки: одна пара «алгоритм + стратегия» до и после улучшения.
struct ComparisonRow {
    scheduler: &'static str,
    strategy: SortStrategy,
    file: String,
    /// Сколько проходов улучшения принято.
    accepted: usize,
    before: Outcome,
    after: Outcome,
}

/// Страница со сводной таблицей; лучшие после улучшения — сверху.
fn render_comparison_index(task_name: &str, rows: &[ComparisonRow]) -> String {
    let mut sorted: Vec<&ComparisonRow> = rows.iter().collect();
    sorted.sort_by_key(|r| (r.after.total_tardiness, r.after.time));
    let mut html = String::new();
    let _ = writeln!(html, "<!DOCTYPE html>\n<html lang=\"ru\"><head><meta charset=\"utf-8\"><title>{0}: до / после</title>", crate::visualization::escape(task_name));
    html.push_str("<style>body{font-family:sans-serif;margin:24px}table{border-collapse:collapse}td,th{border:1px solid #ccc;padding:4px 10px;text-align:right}td:nth-child(-n+2),th:nth-child(-n+2){text-align:left}tr.same td{color:#888}</style></head><body>\n");
    let _ = writeln!(html, "<h2>Задача {}: расписание до, после обратного прохода и после улучшения</h2>", crate::visualization::escape(task_name));
    html.push_str("<p>Строки отсортированы по результату после улучшения (суммарное опоздание, затем длительность). Серые строки — улучшение ничего не изменило.</p>\n");
    html.push_str("<table><tr><th>Алгоритм</th><th>Стратегия</th><th>Длительность до</th><th>после</th><th>Опоздание до</th><th>после</th><th>Принято проходов</th><th>Картинка</th></tr>\n");
    for r in sorted {
        let class = if r.before == r.after { " class=\"same\"" } else { "" };
        let _ = writeln!(html, "<tr{class}><td>{}</td><td>{:?}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td><a href=\"{}\">{}</a></td></tr>", r.scheduler, r.strategy, r.before.time, r.after.time, r.before.total_tardiness, r.after.total_tardiness, r.accepted, r.file, r.file);
    }
    html.push_str("</table></body></html>\n");
    html
}

/// Показатели расписания для каждой стратегии (в порядке `SortStrategy::all()`).
fn run_seed(base_schedule: &Schedule, mode: Mode) -> Result<Vec<Outcome>, String> {
    SortStrategy::all()
        .iter()
        .map(|&strategy| {
            let mut schedule = base_schedule.clone();
            schedule.compute_improved(mode.scheduler, strategy, mode.improve_rounds)?;
            Ok(Outcome::of(&schedule))
        })
        .collect()
}

/// Места раздаются по длительности расписания; при равенстве стратегии делят одно место
/// (иначе выигрывала бы та, что стоит раньше в списке).
fn accumulate(outcomes: &[Outcome], stats: &mut [StrategyStats]) {
    for (stat, outcome) in stats.iter_mut().zip(outcomes) {
        stat.rank_sum += 1 + outcomes
            .iter()
            .filter(|other| other.time < outcome.time)
            .count();
        stat.total_time += u64::from(outcome.time);
        stat.total_tardiness += outcome.total_tardiness;
        stat.max_tardiness += u64::from(outcome.max_tardiness);
        stat.on_time_batches += outcome.on_time_batches;
        stat.batches += outcome.batches;
        stat.run_count += 1;
    }
}

fn save_leaderboard_to_file(path: &Path, label: &str, task_description: &str, stats: &mut [StrategyStats]) -> std::io::Result<()> {
    const NAME_WIDTH: usize = 30;
    const COL: usize = 20;
    const COLUMNS: usize = 5;

    stats.sort_by(|a, b| {
        a.rank_sum
            .cmp(&b.rank_sum)
            .then_with(|| a.avg_time().total_cmp(&b.avg_time()))
    });

    let mut file = BufWriter::new(File::create(path)?);
    writeln!(file, "{label} Leaderboard {}", "-".repeat(10 + NAME_WIDTH + COL * COLUMNS + 2 * (COLUMNS + 1) - label.len() - 13))?;
    writeln!(file, "Task: {task_description}")?;
    writeln!(file, "{:<10}  {:<NAME_WIDTH$}  {:<COL$}  {:<COL$}  {:<COL$}  {:<COL$}  {:<COL$}", "Placement", "Strategy", "Avg time", "Avg total tardiness", "Avg max tardiness", "On time, %", "Total points")?;
    writeln!(file, "{}", "-".repeat(10 + NAME_WIDTH + COL * COLUMNS + 2 * (COLUMNS + 1)))?;

    for (place, s) in stats.iter().enumerate() {
        let medal = if place < 3 { (place + 1).to_string() } else { "-".to_string() };
        writeln!(file, "{:<10}  {:<NAME_WIDTH$}  {:<COL$.1}  {:<COL$.1}  {:<COL$.1}  {:<COL$.1}  {:<COL$}", medal, format!("{:?}", s.strategy), s.avg_time(), s.avg_total_tardiness(), s.avg_max_tardiness(), s.on_time_percent(), s.rank_sum)?;
    }
    file.flush()?;

    println!("Leaderboard saved to {}", path.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outcome(time: Time, total_tardiness: u64, max_tardiness: Time) -> Outcome {
        Outcome { time, total_tardiness, max_tardiness, on_time_batches: 0, batches: 0 }
    }

    #[test]
    fn every_strategy_gets_a_before_after_image() {
        let schedule = crate::instance::load_instance_from_json(Path::new("examples/instances/improving/small_1.json")).unwrap();
        let base = std::env::temp_dir().join(format!("rcpsp_cmp_{}", std::process::id()));
        let out = RunOutput::new(&base, "cmp", String::new(), false).unwrap();

        save_example_schedules(&schedule, "", &ImproveConfig::default(), &out);

        let dir = out.solution_dir.join(SCHEDULES_DIR);
        for scheduler in schedulers::ALL {
            let folder = dir.join(scheduler.name().to_lowercase());
            let svgs = std::fs::read_dir(&folder).unwrap().filter(|e| e.as_ref().unwrap().path().extension().is_some_and(|x| x == "svg")).count();
            assert_eq!(svgs, SortStrategy::all().len(), "{}", folder.display());
        }
        let loose = std::fs::read_dir(&dir).unwrap().filter(|e| e.as_ref().unwrap().path().extension().is_some_and(|x| x == "svg")).count();
        assert_eq!(loose, 0, "svg files must live in the per-scheduler folders");
        let svg = std::fs::read_to_string(dir.join("serial/ShortestDurationFirst.svg")).unwrap();
        assert!(svg.contains("До улучшения: длительность 32") && svg.contains("После улучшения"));
        assert!(std::fs::read_to_string(dir.join("index.html")).unwrap().contains("serial/ShortestDurationFirst.svg"));
        std::fs::remove_dir_all(&base).ok();
    }

    #[test]
    fn equal_times_share_the_same_place() {
        let mut stats: Vec<StrategyStats> = SortStrategy::all()
            .iter()
            .take(3)
            .map(|&s| StrategyStats::new(s))
            .collect();

        accumulate(&[outcome(10, 0, 0), outcome(10, 0, 0), outcome(20, 0, 0)], &mut stats);

        let places: Vec<usize> = stats.iter().map(|s| s.rank_sum).collect();
        assert_eq!(places, vec![1, 1, 3]);
        assert_eq!(stats[2].total_time, 20);
    }

    #[test]
    fn tardiness_is_averaged_over_runs() {
        let mut stats = vec![StrategyStats::new(SortStrategy::Random)];

        accumulate(&[outcome(10, 30, 12)], &mut stats);
        accumulate(&[outcome(10, 10, 4)], &mut stats);

        assert_eq!(stats[0].avg_total_tardiness(), 20.0);
        assert_eq!(stats[0].avg_max_tardiness(), 8.0);
    }

    #[test]
    fn on_time_percent_counts_batches_over_all_runs() {
        let mut stats = vec![StrategyStats::new(SortStrategy::Random)];
        let with = |on_time_batches, batches| Outcome { on_time_batches, batches, ..outcome(10, 0, 0) };

        accumulate(&[with(3, 4)], &mut stats);
        accumulate(&[with(1, 4)], &mut stats);

        assert_eq!(stats[0].on_time_percent(), 50.0);
    }

    #[test]
    fn leaderboard_writes_all_charts() {
        let config = GenerationConfig { seed_count: 2, operation_chains_count: 6, ..GenerationConfig::default() };
        let base = std::env::temp_dir().join(format!("rcpsp_charts_{}", std::process::id()));
        let out = RunOutput::new(&base, "charts", String::new(), false).unwrap();

        run_leaderboard(&config, &out);

        let dir = out.solution_dir.join(CHARTS_DIR);
        let count = std::fs::read_dir(&dir).unwrap().count();
        assert_eq!(count, 2 * METRICS.len() + METRICS.iter().filter(|m| m.comparable_between_modes).count());
        let svg = std::fs::read_to_string(dir.join("on_time_percent.svg")).unwrap();
        assert!(svg.contains("Serial") && svg.contains("Parallel") && svg.contains("Процент партий"));
        std::fs::remove_dir_all(&base).ok();
    }
}
