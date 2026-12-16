//! Сравнение стратегий и алгоритмов на множестве сидов: чем лучше расписание, тем выше место.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use crate::output::RunOutput;
use crate::priority::SortStrategy;
use crate::schedule::Schedule;
use crate::schedule_generator::{GenerationConfig, generate_schedule};
use crate::schedulers::{ParallelScheduler, Scheduler, SerialScheduler};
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

    fn schedule_image_name(&self) -> String {
        format!("schedule_{}.svg", self.suffix())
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
}

impl Outcome {
    fn of(schedule: &Schedule) -> Self {
        Self { time: schedule.total_execute_time(), total_tardiness: schedule.total_tardiness(), max_tardiness: schedule.max_tardiness() }
    }
}

struct StrategyStats {
    strategy: SortStrategy,
    total_time: u64,
    total_tardiness: u64,
    max_tardiness: u64,
    /// Сумма мест по всем запускам (меньше — лучше).
    rank_sum: usize,
    run_count: usize,
}

impl StrategyStats {
    fn new(strategy: SortStrategy) -> Self {
        Self { strategy, total_time: 0, total_tardiness: 0, max_tardiness: 0, rank_sum: 0, run_count: 0 }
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

    save_example_schedules(example, example_label, out);
    save_problem_files(example, out, example_label);
}

/// Строит лучшее расписание каждого режима для `base_schedule` и рисует его диаграммой Ганта.
fn save_example_schedules(base_schedule: &Schedule, label: &str, out: &RunOutput) {
    for mode in Mode::ALL {
        let Some((schedule, strategy)) = Schedule::find_best(base_schedule, mode.scheduler, mode.improve_rounds) else {
            eprintln!("{}: no strategy could build the schedule, image skipped", mode.label());
            continue;
        };
        let path = out.solution_dir.join(mode.schedule_image_name());
        let suffix = if label.is_empty() { String::new() } else { format!(", {label}") };
        let title = format!("{}, стратегия {strategy:?}, задача {}{suffix}", mode.label(), out.task_name);
        match schedule.save_svg(&path, &title) {
            Ok(()) => println!("Schedule image saved to {}", path.display()),
            Err(e) => eprintln!("Failed to save schedule image {}: {e}", path.display()),
        }
    }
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
        stat.run_count += 1;
    }
}

fn save_leaderboard_to_file(path: &Path, label: &str, task_description: &str, stats: &mut [StrategyStats]) -> std::io::Result<()> {
    const NAME_WIDTH: usize = 30;
    const COL: usize = 20;
    const COLUMNS: usize = 4;

    stats.sort_by(|a, b| {
        a.rank_sum
            .cmp(&b.rank_sum)
            .then_with(|| a.avg_time().total_cmp(&b.avg_time()))
    });

    let mut file = BufWriter::new(File::create(path)?);
    writeln!(file, "{label} Leaderboard {}", "-".repeat(10 + NAME_WIDTH + COL * COLUMNS + 2 * (COLUMNS + 1) - label.len() - 13))?;
    writeln!(file, "Task: {task_description}")?;
    writeln!(file, "{:<10}  {:<NAME_WIDTH$}  {:<COL$}  {:<COL$}  {:<COL$}  {:<COL$}", "Placement", "Strategy", "Avg time", "Avg total tardiness", "Avg max tardiness", "Total points")?;
    writeln!(file, "{}", "-".repeat(10 + NAME_WIDTH + COL * COLUMNS + 2 * (COLUMNS + 1)))?;

    for (place, s) in stats.iter().enumerate() {
        let medal = if place < 3 { (place + 1).to_string() } else { "-".to_string() };
        writeln!(file, "{:<10}  {:<NAME_WIDTH$}  {:<COL$.1}  {:<COL$.1}  {:<COL$.1}  {:<COL$}", medal, format!("{:?}", s.strategy), s.avg_time(), s.avg_total_tardiness(), s.avg_max_tardiness(), s.rank_sum)?;
    }
    file.flush()?;

    println!("Leaderboard saved to {}", path.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outcome(time: Time, total_tardiness: u64, max_tardiness: Time) -> Outcome {
        Outcome { time, total_tardiness, max_tardiness }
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
}
