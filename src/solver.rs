use crate::improvement::ImproveConfig;
use crate::priority::{PriorityKey, SortStrategy};
use crate::schedule::Schedule;
use crate::schedulers::{ParallelScheduler, Scheduler, SerialScheduler};

/// Сколько двусторонних проходов `find_best` и лидерборд делают по умолчанию, пока есть улучшение.
pub const DEFAULT_IMPROVE_ROUNDS: usize = 10;

impl Schedule {
    /// Строит расписание по готовым ключам приоритета (прошлый результат сбрасывается).
    pub(crate) fn run(&mut self, scheduler: &dyn Scheduler, keys: &[PriorityKey]) -> Result<(), String> {
        self.reset();
        scheduler.build(self, keys)
    }

    /// Строит расписание выбранным алгоритмом и правилом приоритета (прошлый результат сбрасывается).
    pub fn compute(&mut self, scheduler: &dyn Scheduler, strategy: SortStrategy) -> Result<(), String> {
        let keys = self.priority_keys(strategy)?;
        self.run(scheduler, &keys)
    }

    /// То же, что `compute`, но затем расписание улучшается двусторонним проходом (см. `improve`).
    pub fn compute_improved(&mut self, scheduler: &dyn Scheduler, strategy: SortStrategy, max_rounds: usize) -> Result<(), String> {
        self.compute_improved_with(scheduler, strategy, &ImproveConfig { max_rounds, ..ImproveConfig::default() })
    }

    /// То же, что `compute_improved`, но с явными настройками улучшения (см. `ImproveConfig`).
    pub fn compute_improved_with(&mut self, scheduler: &dyn Scheduler, strategy: SortStrategy, config: &ImproveConfig) -> Result<(), String> {
        self.compute(scheduler, strategy)?;
        self.improve_with(scheduler, config).map(|_| ())
    }

    pub fn compute_serial(&mut self, strategy: SortStrategy) -> Result<(), String> {
        self.compute(&SerialScheduler, strategy)
    }

    pub fn compute_parallel(&mut self, strategy: SortStrategy) -> Result<(), String> {
        self.compute(&ParallelScheduler, strategy)
    }

    /// Перебирает все стратегии и возвращает расписание с наилучшим качеством (см. `Schedule::quality`: опоздание партий, затем длительность).
    /// При `improve_rounds > 0` каждое расписание дополнительно улучшается двусторонним проходом.
    /// `None`, если ни одна стратегия не смогла построить расписание.
    pub fn find_best(original: &Schedule, scheduler: &dyn Scheduler, improve_rounds: usize) -> Option<(Schedule, SortStrategy)> {
        Self::find_best_with(original, scheduler, &ImproveConfig { max_rounds: improve_rounds, ..ImproveConfig::default() })
    }

    /// То же, что `find_best`, но с явными настройками улучшения; `max_rounds == 0` отключает его.
    pub fn find_best_with(original: &Schedule, scheduler: &dyn Scheduler, config: &ImproveConfig) -> Option<(Schedule, SortStrategy)> {
        SortStrategy::all()
            .iter()
            .filter_map(|&strategy| {
                let mut schedule = original.clone();
                match schedule.compute_improved_with(scheduler, strategy, config) {
                    Ok(()) => Some((schedule, strategy)),
                    Err(e) => {
                        eprintln!("{scheduler:?} with strategy {strategy:?} failed: {e}");
                        None
                    }
                }
            })
            .min_by_key(|(schedule, _)| schedule.quality())
    }
}
