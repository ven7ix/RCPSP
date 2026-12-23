//! Исследование улучшения расписания: те же задачи строятся без улучшения и с ним, для каждого
//! алгоритма и каждой стратегии собирается статистика по всем сидам.
//!
//! Результат — таблица `improvement_study.txt`, данные `improvement_study.csv` и диаграммы
//! `charts/study_*.svg` в папке `solution`.

use std::fmt::Write as _;
use std::time::Instant;

use crate::charts::{BLUE, BarChart, GREEN, Series};
use crate::improvement::ImproveConfig;
use crate::output::RunOutput;
use crate::priority::SortStrategy;
use crate::schedule::Schedule;
use crate::schedule_generator::{GenerationConfig, generate_schedule};
use crate::schedulers;

/// Суммы показателей по запускам.
#[derive(Clone, Default)]
struct Sums {
    makespan: u64,
    total_tardiness: u64,
    max_tardiness: u64,
    on_time_batches: usize,
    batches: usize,
    /// Сумма относительных отставаний от нижней границы, в долях.
    gap: f64,
}

impl Sums {
    fn add(&mut self, schedule: &Schedule, lower_bound: u32) {
        let tardiness = schedule.batch_tardiness();
        let makespan = schedule.total_execute_time();
        self.makespan += u64::from(makespan);
        self.total_tardiness += schedule.total_tardiness();
        self.max_tardiness += u64::from(schedule.max_tardiness());
        self.on_time_batches += tardiness.iter().filter(|&&t| t == 0).count();
        self.batches += tardiness.len();
        self.gap += (f64::from(makespan) - f64::from(lower_bound)) / f64::from(lower_bound.max(1));
    }

    fn merge(&mut self, other: &Sums) {
        self.makespan += other.makespan;
        self.total_tardiness += other.total_tardiness;
        self.max_tardiness += other.max_tardiness;
        self.on_time_batches += other.on_time_batches;
        self.batches += other.batches;
        self.gap += other.gap;
    }
}

/// Статистика одной пары «алгоритм + стратегия» (или «лучшая из стратегий»).
#[derive(Clone, Default)]
struct Cell {
    runs: usize,
    plain: Sums,
    improved: Sums,
    /// Улучшенное расписание строго лучше по критерию качества / строго хуже.
    better_runs: usize,
    worse_runs: usize,
    /// Короче по длительности.
    shorter_runs: usize,
    accepted_rounds: usize,
    /// Сумма относительных сокращений длительности, в долях.
    makespan_reduction: f64,
    plain_nanos: u128,
    improve_nanos: u128,
}

impl Cell {
    fn merge(&mut self, other: &Cell) {
        self.runs += other.runs;
        self.plain.merge(&other.plain);
        self.improved.merge(&other.improved);
        self.better_runs += other.better_runs;
        self.worse_runs += other.worse_runs;
        self.shorter_runs += other.shorter_runs;
        self.accepted_rounds += other.accepted_rounds;
        self.makespan_reduction += other.makespan_reduction;
        self.plain_nanos += other.plain_nanos;
        self.improve_nanos += other.improve_nanos;
    }

    fn record(&mut self, plain: &Schedule, improved: &Schedule, accepted: usize, lower_bound: u32) {
        self.runs += 1;
        self.plain.add(plain, lower_bound);
        self.improved.add(improved, lower_bound);
        match improved.quality().cmp(&plain.quality()) {
            std::cmp::Ordering::Less => self.better_runs += 1,
            std::cmp::Ordering::Greater => self.worse_runs += 1,
            std::cmp::Ordering::Equal => {}
        }
        let (before, after) = (plain.total_execute_time(), improved.total_execute_time());
        if after < before {
            self.shorter_runs += 1;
        }
        self.accepted_rounds += accepted;
        self.makespan_reduction += (f64::from(before) - f64::from(after)) / f64::from(before.max(1));
    }

    fn runs_f(&self) -> f64 {
        self.runs.max(1) as f64
    }

    fn avg(&self, sum: u64) -> f64 {
        sum as f64 / self.runs_f()
    }

    fn percent(part: f64, whole: f64) -> f64 {
        if whole == 0.0 { 0.0 } else { 100.0 * part / whole }
    }

    /// Сокращение среднего показателя в процентах (положительное — стало лучше).
    fn reduction(before: u64, after: u64) -> f64 {
        if before == 0 { 0.0 } else { 100.0 * (before as f64 - after as f64) / before as f64 }
    }

    fn on_time(sums: &Sums) -> f64 {
        Self::percent(sums.on_time_batches as f64, sums.batches as f64)
    }

    fn makespan_reduction_percent(&self) -> f64 {
        Self::reduction(self.plain.makespan, self.improved.makespan)
    }

    fn tardiness_reduction_percent(&self) -> f64 {
        Self::reduction(self.plain.total_tardiness, self.improved.total_tardiness)
    }

    fn improved_share(&self) -> f64 {
        Self::percent(self.better_runs as f64, self.runs_f())
    }

    fn avg_rounds(&self) -> f64 {
        self.accepted_rounds as f64 / self.runs_f()
    }

    fn plain_millis(&self) -> f64 {
        self.plain_nanos as f64 / 1e6 / self.runs_f()
    }

    fn improve_millis(&self) -> f64 {
        self.improve_nanos as f64 / 1e6 / self.runs_f()
    }
}

/// Нижняя граница длительности: больше из длины критического пути (с временами готовности партий)
/// и загрузки самой нагруженной группы ресурсов на один ресурс.
pub fn lower_bound(schedule: &Schedule) -> u32 {
    let critical = schedule
        .compute_critical_path_data()
        .map_or(0, |data| data.earliest_finish.iter().copied().max().unwrap_or(0));
    let mut load = vec![0u64; schedule.resource_groups.len()];
    for op in &schedule.operations {
        load[op.assigned_resource_group_id] += u64::from(op.duration);
    }
    let resources = load
        .iter()
        .zip(&schedule.resource_groups)
        .filter(|(_, group)| !group.resources.is_empty())
        .map(|(&sum, group)| sum.div_ceil(group.resources.len() as u64) as u32)
        .max()
        .unwrap_or(0);
    critical.max(resources)
}

/// Результаты по одному сиду: ячейки `[алгоритм][стратегия]` и «лучшая из стратегий» по алгоритму.
struct SeedResult {
    cells: Vec<Vec<Cell>>,
    best: Vec<Cell>,
}

fn run_seed(base: &Schedule, config: &ImproveConfig) -> Result<SeedResult, String> {
    let bound = lower_bound(base);
    let mut cells = Vec::new();
    let mut best = Vec::new();
    for scheduler in schedulers::ALL {
        let mut row = Vec::new();
        let mut best_plain: Option<Schedule> = None;
        let mut best_improved: Option<Schedule> = None;
        let mut best_rounds = 0;
        for &strategy in SortStrategy::all() {
            let mut plain = base.clone();
            let started = Instant::now();
            plain.compute(scheduler, strategy)?;
            let plain_nanos = started.elapsed().as_nanos();
            let mut improved = plain.clone();
            let started = Instant::now();
            let accepted = improved.improve_with(scheduler, config)?;
            let improve_nanos = started.elapsed().as_nanos();

            let mut cell = Cell::default();
            cell.record(&plain, &improved, accepted, bound);
            cell.plain_nanos = plain_nanos;
            cell.improve_nanos = improve_nanos;
            row.push(cell);

            if best_plain.as_ref().is_none_or(|b| plain.quality() < b.quality()) {
                best_plain = Some(plain);
            }
            if best_improved.as_ref().is_none_or(|b| improved.quality() < b.quality()) {
                best_improved = Some(improved);
                best_rounds = accepted;
            }
        }
        let mut cell = Cell::default();
        if let (Some(plain), Some(improved)) = (&best_plain, &best_improved) {
            cell.record(plain, improved, best_rounds, bound);
        }
        cells.push(row);
        best.push(cell);
    }
    Ok(SeedResult { cells, best })
}

/// Прогоняет исследование на всех сидах конфигурации (потоки делят сиды поровну).
pub fn run_improvement_study(config: &GenerationConfig, improve: &ImproveConfig, out: &RunOutput) {
    let seeds: Vec<u64> = (config.random_seed..config.random_seed + config.seed_count).collect();
    let strategies = SortStrategy::all().len();
    let scheduler_count = schedulers::ALL.len();
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(seeds.len().max(1));
    println!("Improvement study: {} tasks, {threads} threads", seeds.len());

    let mut cells = vec![vec![Cell::default(); strategies]; scheduler_count];
    let mut best = vec![Cell::default(); scheduler_count];
    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..threads)
            .map(|worker| {
                let seeds = &seeds;
                scope.spawn(move || {
                    let mut cells = vec![vec![Cell::default(); strategies]; scheduler_count];
                    let mut best = vec![Cell::default(); scheduler_count];
                    for (index, &seed) in seeds.iter().enumerate().filter(|(i, _)| i % threads == worker) {
                        let mut seeded = config.clone();
                        seeded.random_seed = seed;
                        let mut base = generate_schedule(&seeded);
                        base.random_seed = seed;
                        match run_seed(&base, improve) {
                            Ok(result) => {
                                for (row, new_row) in cells.iter_mut().zip(&result.cells) {
                                    for (cell, new) in row.iter_mut().zip(new_row) {
                                        cell.merge(new);
                                    }
                                }
                                for (cell, new) in best.iter_mut().zip(&result.best) {
                                    cell.merge(new);
                                }
                            }
                            Err(e) => eprintln!("Seed {seed}: {e}"),
                        }
                        if index % 50 == 0 {
                            println!("  seed {seed} done (worker {worker})");
                        }
                    }
                    (cells, best)
                })
            })
            .collect();
        for handle in handles {
            let (part_cells, part_best) = handle.join().expect("study worker panicked");
            for (row, part_row) in cells.iter_mut().zip(&part_cells) {
                for (cell, part) in row.iter_mut().zip(part_row) {
                    cell.merge(part);
                }
            }
            for (cell, part) in best.iter_mut().zip(&part_best) {
                cell.merge(part);
            }
        }
    });

    let names: Vec<&str> = schedulers::ALL.iter().map(|s| s.name()).collect();
    let report = render_report(&names, &cells, &best, improve, &out.description);
    let csv = render_csv(&names, &cells, &best);
    for (file, text) in [("improvement_study.txt", report), ("improvement_study.csv", csv)] {
        let path = out.solution_dir.join(file);
        match std::fs::write(&path, text) {
            Ok(()) => println!("Saved {}", path.display()),
            Err(e) => eprintln!("Failed to save {}: {e}", path.display()),
        }
    }
    save_charts(&cells, out);
}

fn render_report(names: &[&str], cells: &[Vec<Cell>], best: &[Cell], improve: &ImproveConfig, description: &str) -> String {
    let mut text = String::new();
    let _ = writeln!(text, "Improvement study: {description}");
    let _ = writeln!(text, "improve config: max_rounds {}, backward {:?}, forward {:?}\n", improve.max_rounds, improve.backward, improve.forward);
    for (name, row) in names.iter().zip(cells) {
        let _ = writeln!(text, "== {name} ==");
        let _ = writeln!(text, "{:<28} {:>8} {:>8} {:>7} {:>9} {:>9} {:>7} {:>7} {:>7} {:>8} {:>7} {:>9} {:>9}", "Strategy", "Cmax", "Cmax+", "d%", "Tard", "Tard+", "d%", "OnT%", "OnT+%", "Better%", "Rounds", "ms plain", "ms impr");
        for (&strategy, cell) in SortStrategy::all().iter().zip(row) {
            let _ = writeln!(text, "{}", cell_line(&format!("{strategy:?}"), cell));
        }
        let _ = writeln!(text);
    }
    let _ = writeln!(text, "== Best of all strategies per task (by quality) ==");
    for (name, cell) in names.iter().zip(best) {
        let _ = writeln!(text, "{}", cell_line(name, cell));
    }
    let _ = writeln!(text, "\nGap to lower bound (mean relative excess of Cmax, %):");
    for (name, row) in names.iter().zip(cells) {
        for (&strategy, cell) in SortStrategy::all().iter().zip(row) {
            let _ = writeln!(text, "{name:<10} {strategy:<28?} plain {:>6.2}  improved {:>6.2}", 100.0 * cell.plain.gap / cell.runs_f(), 100.0 * cell.improved.gap / cell.runs_f());
        }
    }
    for (name, cell) in names.iter().zip(best) {
        let _ = writeln!(text, "{name:<10} {:<28} plain {:>6.2}  improved {:>6.2}", "best of strategies", 100.0 * cell.plain.gap / cell.runs_f(), 100.0 * cell.improved.gap / cell.runs_f());
    }
    text
}

fn cell_line(label: &str, c: &Cell) -> String {
    format!(
        "{label:<28} {:>8.1} {:>8.1} {:>7.2} {:>9.1} {:>9.1} {:>7.2} {:>7.1} {:>7.1} {:>8.1} {:>7.2} {:>9.2} {:>9.2}",
        c.avg(c.plain.makespan),
        c.avg(c.improved.makespan),
        c.makespan_reduction_percent(),
        c.avg(c.plain.total_tardiness),
        c.avg(c.improved.total_tardiness),
        c.tardiness_reduction_percent(),
        Cell::on_time(&c.plain),
        Cell::on_time(&c.improved),
        c.improved_share(),
        c.avg_rounds(),
        c.plain_millis(),
        c.improve_millis(),
    )
}

fn render_csv(names: &[&str], cells: &[Vec<Cell>], best: &[Cell]) -> String {
    let mut csv = String::from("scheduler,strategy,runs,makespan_plain,makespan_improved,tardiness_plain,tardiness_improved,max_tardiness_plain,max_tardiness_improved,on_time_plain,on_time_improved,better_runs,worse_runs,shorter_runs,avg_rounds,avg_makespan_reduction_percent,ms_plain,ms_improve,gap_plain_percent,gap_improved_percent\n");
    let mut line = |scheduler: &str, strategy: String, c: &Cell| {
        let _ = writeln!(
            csv,
            "{scheduler},{strategy},{},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3},{},{},{},{:.4},{:.4},{:.4},{:.4},{:.4},{:.4}",
            c.runs,
            c.avg(c.plain.makespan),
            c.avg(c.improved.makespan),
            c.avg(c.plain.total_tardiness),
            c.avg(c.improved.total_tardiness),
            c.avg(c.plain.max_tardiness),
            c.avg(c.improved.max_tardiness),
            Cell::on_time(&c.plain),
            Cell::on_time(&c.improved),
            c.better_runs,
            c.worse_runs,
            c.shorter_runs,
            c.avg_rounds(),
            100.0 * c.makespan_reduction / c.runs_f(),
            c.plain_millis(),
            c.improve_millis(),
            100.0 * c.plain.gap / c.runs_f(),
            100.0 * c.improved.gap / c.runs_f(),
        );
    };
    for (name, row) in names.iter().zip(cells) {
        for (&strategy, cell) in SortStrategy::all().iter().zip(row) {
            line(name, format!("{strategy:?}"), cell);
        }
    }
    for (name, cell) in names.iter().zip(best) {
        line(name, "BestOfStrategies".to_string(), cell);
    }
    csv
}

/// Диаграммы: что даёт улучшение по каждой стратегии (Serial против Parallel).
fn save_charts(cells: &[Vec<Cell>], out: &RunOutput) {
    let dir = out.solution_dir.join("charts");
    if let Err(e) = std::fs::create_dir_all(&dir) {
        eprintln!("Failed to create {}: {e}", dir.display());
        return;
    }
    let (serial, parallel) = (&cells[0], &cells[1]);
    // Строки идут по убыванию эффекта у Serial.
    let mut order: Vec<usize> = (0..SortStrategy::all().len()).collect();
    order.sort_by(|&a, &b| serial[b].makespan_reduction_percent().total_cmp(&serial[a].makespan_reduction_percent()));
    let rows: Vec<String> = order.iter().map(|&i| format!("{:?}", SortStrategy::all()[i])).collect();

    type Value = fn(&Cell) -> f64;
    let charts: [(&str, &str, usize, Value); 5] = [
        ("study_makespan_reduction.svg", "Сокращение средней длительности расписания, % (больше – лучше)", 2, Cell::makespan_reduction_percent),
        ("study_tardiness_reduction.svg", "Сокращение суммарного опоздания, % (больше – лучше)", 2, Cell::tardiness_reduction_percent),
        ("study_improved_share.svg", "Доля запусков, где улучшение дало выигрыш, % (больше – лучше)", 1, Cell::improved_share),
        ("study_rounds.svg", "Среднее число принятых раундов улучшения", 2, Cell::avg_rounds),
        ("study_time_overhead.svg", "Время улучшения относительно построения расписания, раз", 1, |c| c.improve_millis() / c.plain_millis().max(1e-9)),
    ];
    let mut saved = 0;
    for (file, label, decimals, value) in charts {
        let chart = BarChart {
            rows: rows.clone(),
            series: vec![
                Series { name: "Serial".into(), color: GREEN, values: order.iter().map(|&i| value(&serial[i])).collect() },
                Series { name: "Parallel".into(), color: BLUE, values: order.iter().map(|&i| value(&parallel[i])).collect() },
            ],
            value_label: label.to_string(),
            category_label: "Стратегия сортировки".to_string(),
            decimals,
        };
        match chart.save_svg(dir.join(file)) {
            Ok(()) => saved += 1,
            Err(e) => eprintln!("Failed to save chart {file}: {e}"),
        }
    }
    println!("{saved} study charts saved to {}", dir.display());
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn small_config() -> GenerationConfig {
        GenerationConfig { seed_count: 4, operation_chains_count: 8, ..GenerationConfig::default() }
    }

    #[test]
    fn lower_bound_never_exceeds_any_schedule() {
        for seed in 0..5 {
            let mut config = small_config();
            config.random_seed = seed;
            let mut base = generate_schedule(&config);
            let bound = lower_bound(&base);
            for scheduler in schedulers::ALL {
                base.compute(scheduler, SortStrategy::LongestCriticalPathFirst).unwrap();
                assert!(bound <= base.total_execute_time(), "seed {seed}");
            }
        }
    }

    #[test]
    fn study_never_makes_results_worse_and_writes_outputs() {
        let base = std::env::temp_dir().join(format!("rcpsp_study_{}", std::process::id()));
        let out = RunOutput::new(&base, "study", String::new(), false).unwrap();

        run_improvement_study(&small_config(), &ImproveConfig::default(), &out);

        let csv = std::fs::read_to_string(out.solution_dir.join("improvement_study.csv")).unwrap();
        // Заголовок + по строке на каждую стратегию каждого алгоритма + «лучшая из стратегий».
        assert_eq!(csv.lines().count(), 1 + schedulers::ALL.len() * (SortStrategy::all().len() + 1));
        for line in csv.lines().skip(1) {
            let fields: Vec<&str> = line.split(',').collect();
            assert_eq!(fields[2], "4", "{line}");
            assert_eq!(fields[12], "0", "improvement must never worsen quality: {line}");
        }
        assert!(Path::new(&out.solution_dir.join("charts/study_makespan_reduction.svg")).exists());
        std::fs::remove_dir_all(&base).ok();
    }
}
