//! Поиск задач, на которых `improve` действительно помогает.
//!
//! Запуск: `cargo run --release --example find_improving_tasks`
//!
//! Для каждого размера генерируются тысячи случайных задач. Каждая задача считается всеми
//! 11 стратегиями обоими планировщиками (Serial и Parallel) без улучшения и с ним.
//! Главная мера выигрыша — строгая: насколько лучшая длительность после улучшения короче лучшей
//! длительности среди всех стратегий без улучшения (то есть улучшение побеждает даже
//! удачный выбор правила приоритета). Задача оценивается по худшему из двух планировщиков, чтобы
//! выигрыш был и у Serial, и у Parallel; среднее по стратегиям учитывается как добавка.
//! Лучшие задачи сохраняются в `examples/instances/improving/`, там же пишется README.md.
//! Срок партии задаётся равным лучшей найденной длительности, поэтому опоздание показывает,
//! сколько расписание уступает лучшему найденному.

use std::fmt::Write as _;
use std::path::Path;

use rand::{RngExt, SeedableRng, rngs::StdRng};
use rcpsp::instance::{BatchSpec, Instance, OperationSpec};
use rcpsp::priority::SortStrategy;
use rcpsp::schedule::Schedule;
use rcpsp::schedulers::{ParallelScheduler, Scheduler, SerialScheduler};
use rcpsp::solver::DEFAULT_IMPROVE_ROUNDS;
use rcpsp::time::Time;

struct Tier {
    name: &'static str,
    operations: usize,
    max_groups: usize,
    max_group_size: usize,
    max_duration: Time,
    /// Вероятность связи между парой операций (i < j); задаёт плотность графа.
    edge_probability: f64,
    candidates: usize,
    keep: usize,
}

const TIERS: [Tier; 3] = [
    Tier { name: "small", operations: 10, max_groups: 3, max_group_size: 2, max_duration: 9, edge_probability: 0.18, candidates: 30_000, keep: 3 },
    Tier { name: "medium", operations: 30, max_groups: 3, max_group_size: 3, max_duration: 9, edge_probability: 0.06, candidates: 10_000, keep: 2 },
    Tier { name: "large", operations: 80, max_groups: 4, max_group_size: 3, max_duration: 12, edge_probability: 0.025, candidates: 4_000, keep: 2 },
];

fn random_instance(rng: &mut StdRng, tier: &Tier) -> Instance {
    let groups = rng.random_range(2..=tier.max_groups);
    let resource_groups: Vec<usize> = (0..groups)
        .map(|_| rng.random_range(1..=tier.max_group_size))
        .collect();
    let operations = (0..tier.operations)
        .map(|id| OperationSpec {
            // У небольших задач операции получают буквы, чтобы диаграммы читались.
            name: (tier.operations <= 26).then(|| char::from(b'A' + id as u8).to_string()),
            duration: rng.random_range(1..=tier.max_duration),
            batch: 0,
            group: rng.random_range(0..groups),
        })
        .collect();
    let mut precedences = Vec::new();
    for from in 0..tier.operations {
        for to in from + 1..tier.operations {
            if rng.random::<f64>() < tier.edge_probability {
                precedences.push((from, to));
            }
        }
    }
    // Срок пока не задан: без него опоздание не мешает сравнивать длительности.
    Instance { resource_groups, batches: vec![BatchSpec { start_time: 0, due_time: Time::MAX / 2, priority: 0 }], operations, precedences, random_seed: 0 }
}

struct Run {
    strategy: SortStrategy,
    before: Time,
    after: Time,
}

fn run_all(base: &Schedule, scheduler: &dyn Scheduler) -> Option<Vec<Run>> {
    SortStrategy::all()
        .iter()
        .map(|&strategy| {
            let mut schedule = base.clone();
            schedule.compute(scheduler, strategy).ok()?;
            let before = schedule.total_execute_time();
            schedule.improve(scheduler, DEFAULT_IMPROVE_ROUNDS).ok()?;
            Some(Run { strategy, before, after: schedule.total_execute_time() })
        })
        .collect()
}

fn mean_gain(runs: &[Run]) -> f64 {
    runs.iter()
        .map(|r| f64::from(r.before - r.after) / f64::from(r.before))
        .sum::<f64>()
        / runs.len() as f64
}

/// Запуск с наибольшим абсолютным выигрышем.
fn strongest(runs: &[Run]) -> &Run {
    runs.iter()
        .max_by_key(|r| r.before - r.after)
        .unwrap()
}

fn mean(runs: &[Run], value: impl Fn(&Run) -> Time) -> f64 {
    runs.iter().map(|r| f64::from(value(r))).sum::<f64>() / runs.len() as f64
}

struct Candidate {
    instance: Instance,
    serial: Vec<Run>,
    parallel: Vec<Run>,
}

/// Насколько лучшая длительность после улучшения короче лучшей длительности без него.
fn best_gain(runs: &[Run]) -> f64 {
    let before = runs.iter().map(|r| r.before).min().unwrap();
    let after = runs.iter().map(|r| r.after).min().unwrap();
    f64::from(before - after) / f64::from(before)
}

impl Candidate {
    fn score(&self) -> f64 {
        best_gain(&self.serial).min(best_gain(&self.parallel)) + 0.1 * mean_gain(&self.serial).min(mean_gain(&self.parallel))
    }

    fn best_before(&self) -> Time {
        self.serial
            .iter()
            .chain(&self.parallel)
            .map(|r| r.before)
            .min()
            .unwrap()
    }

    /// Нижняя оценка длительности: критический путь и загрузка самой нагруженной группы.
    fn lower_bound(&self) -> Time {
        let schedule = self.instance.to_schedule().unwrap();
        let critical_path = schedule.compute_critical_path_data().unwrap().earliest_finish.into_iter().max().unwrap_or(0);
        let load = self
            .instance
            .resource_groups
            .iter()
            .enumerate()
            .map(|(group, &size)| {
                let work: Time = self.instance.operations.iter().filter(|op| op.group == group).map(|op| op.duration).sum();
                work.div_ceil(size as Time)
            })
            .max()
            .unwrap_or(0);
        critical_path.max(load)
    }

    fn best_known(&self) -> Time {
        self.serial
            .iter()
            .chain(&self.parallel)
            .map(|r| r.after)
            .min()
            .unwrap()
    }
}

fn evaluate(instance: Instance) -> Option<Candidate> {
    let base = instance.to_schedule().ok()?;
    let serial = run_all(&base, &SerialScheduler)?;
    let parallel = run_all(&base, &ParallelScheduler)?;
    Some(Candidate { instance, serial, parallel })
}

fn main() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/instances/improving");
    std::fs::create_dir_all(&dir).unwrap();

    let mut readme = String::from("# Задачи, на которых `improve` помогает\n\nФайлы создаёт `cargo run --release --example find_improving_tasks`. Для каждой задачи расписание строится\nвсеми 11 стратегиями обоими планировщиками, затем улучшается. В таблице — средняя по стратегиям\nдлительность до и после улучшения. Срок партии равен лучшей найденной длительности.\n\n| Файл | Операций | Группы ресурсов | Serial: среднее по стратегиям | Parallel: среднее по стратегиям | Лучшая стратегия без улучшения → с улучшением | Нижняя оценка |\n|---|---|---|---|---|---|---|\n");

    for (tier_index, tier) in TIERS.iter().enumerate() {
        let mut rng = StdRng::seed_from_u64(1000 + tier_index as u64);
        let mut found: Vec<Candidate> = Vec::new();
        for _ in 0..tier.candidates {
            let Some(candidate) = evaluate(random_instance(&mut rng, tier)) else { continue };
            if candidate.score() <= 0.0 {
                continue;
            }
            found.push(candidate);
            found.sort_by(|a, b| b.score().total_cmp(&a.score()));
            found.truncate(tier.keep);
        }

        for (index, mut candidate) in found.into_iter().enumerate() {
            candidate.instance.batches[0].due_time = candidate.best_known();
            let file = format!("{}_{}.json", tier.name, index + 1);
            let path = dir.join(&file);
            std::fs::write(&path, serde_json::to_string_pretty(&candidate.instance).unwrap() + "\n").unwrap();

            let describe = |runs: &[Run]| format!("{:.1} → {:.1} (−{:.0}%)", mean(runs, |r| r.before), mean(runs, |r| r.after), mean_gain(runs) * 100.0);
            println!("{file}: Serial {}, Parallel {}; лучшая без улучшения {} → с улучшением {}, нижняя оценка {}", describe(&candidate.serial), describe(&candidate.parallel), candidate.best_before(), candidate.best_known(), candidate.lower_bound());
            let (s, p) = (strongest(&candidate.serial), strongest(&candidate.parallel));
            println!("    сильнее всего: Serial/{:?} {} → {}, Parallel/{:?} {} → {}", s.strategy, s.before, s.after, p.strategy, p.before, p.after);

            let _ = writeln!(readme, "| `{file}` | {} | {:?} | {} | {} | {} → {} | {} |", candidate.instance.operations.len(), candidate.instance.resource_groups, describe(&candidate.serial), describe(&candidate.parallel), candidate.best_before(), candidate.best_known(), candidate.lower_bound());
        }
    }

    readme.push_str("\nЗапуск на файле: `cargo run --release -- --instance examples/instances/improving/small_1.json --problem`.\nВ `output/<имя>/solution` лежат лидерборды и диаграммы расписаний (с улучшением и без).\n");
    std::fs::write(dir.join("README.md"), readme).unwrap();
}
