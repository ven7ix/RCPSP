use rand::{RngExt, SeedableRng, rngs::StdRng};

use crate::schedule::Schedule;

/// Ключ сортировки операции: меньше — планируется раньше.
pub type PriorityKey = (i64, i64);

/// Правило приоритета: какую из доступных операций планировать первой.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SortStrategy {
    PriorityThenDueTime,
    DueTimeThenPriority,
    ShortestDurationFirst,
    LongestDurationFirst,
    MostSuccessorsFirst,
    FewestSuccessorsFirst,
    LongestSuccessorDuration,
    ShortestSuccessorDuration,
    EarliestDueDate,
    LongestCriticalPathFirst,
    /// Улучшенный EDD: срок партии минус длина хвоста операции (она сама и самый длинный путь за ней).
    /// Так операция с длинным хвостом считается срочнее, чем её партия с тем же сроком.
    EarliestOperationDueDate,
    Random,
}

impl SortStrategy {
    const ALL: [SortStrategy; 12] = [SortStrategy::PriorityThenDueTime, SortStrategy::DueTimeThenPriority, SortStrategy::ShortestDurationFirst, SortStrategy::LongestDurationFirst, SortStrategy::MostSuccessorsFirst, SortStrategy::FewestSuccessorsFirst, SortStrategy::LongestSuccessorDuration, SortStrategy::ShortestSuccessorDuration, SortStrategy::EarliestDueDate, SortStrategy::LongestCriticalPathFirst, SortStrategy::EarliestOperationDueDate, SortStrategy::Random];

    pub fn all() -> &'static [SortStrategy] {
        &Self::ALL
    }
}

impl Schedule {
    /// Ключ приоритета каждой операции по выбранной стратегии: чем меньше, тем раньше операция планируется.
    /// Все правила статические, поэтому ключи считаются один раз. При равных ключах побеждает та операция,
    /// которая раньше стала доступной (FIFO) — это перемешивает цепочки, а не планирует их по одной.
    pub(crate) fn priority_keys(&self, strategy: SortStrategy) -> Result<Vec<PriorityKey>, String> {
        let path_lengths = match strategy {
            SortStrategy::LongestCriticalPathFirst => self.compute_critical_path_data()?.path_lengths,
            _ => Vec::new(),
        };
        let operation_due = match strategy {
            SortStrategy::EarliestOperationDueDate => self.operation_due_dates()?,
            _ => Vec::new(),
        };
        let mut rng = StdRng::seed_from_u64(self.random_seed);

        let keys = self
            .operations
            .iter()
            .enumerate()
            .map(|(id, op)| {
                let batch = &self.batches[op.assigned_batch_id];
                let (priority, due) = (batch.priority as i64, i64::from(batch.due_time));
                let successors_duration: i64 = op
                    .successor_ids
                    .iter()
                    .map(|&s| i64::from(self.operations[s].duration))
                    .sum();
                let successors_count = op.successor_ids.len() as i64;
                let duration = i64::from(op.duration);

                match strategy {
                    SortStrategy::PriorityThenDueTime => (priority, due),
                    SortStrategy::DueTimeThenPriority => (due, priority),
                    SortStrategy::ShortestDurationFirst => (duration, 0),
                    SortStrategy::LongestDurationFirst => (-duration, 0),
                    SortStrategy::MostSuccessorsFirst => (-successors_count, 0),
                    SortStrategy::FewestSuccessorsFirst => (successors_count, 0),
                    SortStrategy::LongestSuccessorDuration => (-successors_duration, 0),
                    SortStrategy::ShortestSuccessorDuration => (successors_duration, 0),
                    SortStrategy::EarliestDueDate => (due, 0),
                    SortStrategy::LongestCriticalPathFirst => (-i64::from(path_lengths[id]), 0),
                    SortStrategy::EarliestOperationDueDate => (operation_due[id], priority),
                    SortStrategy::Random => (i64::from(rng.random::<u32>()), 0),
                }
            })
            .collect();
        Ok(keys)
    }
}

/// Дополнительная компонента ключа приоритета (при равенстве главной): что считать «срочнее».
/// Значение «меньше — срочнее» в прямом времени; в обратном проходе знак меняется на противоположный,
/// потому что в зеркальной задаче раньше планируется то, что в исходном времени стоит позже.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tiebreak {
    /// Не различать (ничьи решает порядок появления в фронте).
    None,
    /// Порядок в предыдущем расписании (сохраняет его структуру).
    PreviousStart,
    /// Срок партии (`due_time`).
    DueTime,
    /// Приоритет партии (меньше — важнее).
    Priority,
    /// Срок операции: срок партии минус длина хвоста (см. `SortStrategy::EarliestOperationDueDate`).
    OperationDueDate,
}

impl Schedule {
    /// Срок каждой операции: `due_time` партии минус длина хвоста операции (сама операция и самый
    /// длинный путь за ней). Чем меньше, тем раньше операция должна начаться, чтобы партия успела.
    pub(crate) fn operation_due_dates(&self) -> Result<Vec<i64>, String> {
        let tails = self.compute_critical_path_data()?.path_lengths;
        Ok(self
            .operations
            .iter()
            .zip(tails)
            .map(|(op, tail)| i64::from(self.batches[op.assigned_batch_id].due_time) - i64::from(tail))
            .collect())
    }

    /// Значение дополнительной компоненты для каждой операции в прямом времени (меньше — срочнее).
    pub(crate) fn tiebreak_values(&self, tiebreak: Tiebreak) -> Result<Vec<i64>, String> {
        let per_operation = |value: &dyn Fn(&crate::job::Operation) -> i64| self.operations.iter().map(value).collect();
        Ok(match tiebreak {
            Tiebreak::None => vec![0; self.operations.len()],
            Tiebreak::PreviousStart => {
                if self.operations.iter().any(|op| !op.is_scheduled()) {
                    return Err("previous start needs a computed schedule".to_string());
                }
                per_operation(&|op| i64::from(op.scheduled_span.map_or(0, |span| span.start)))
            }
            Tiebreak::DueTime => per_operation(&|op| i64::from(self.batches[op.assigned_batch_id].due_time)),
            Tiebreak::Priority => per_operation(&|op| self.batches[op.assigned_batch_id].priority as i64),
            Tiebreak::OperationDueDate => self.operation_due_dates()?,
        })
    }
}
