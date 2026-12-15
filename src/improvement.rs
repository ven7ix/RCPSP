//! Двусторонний проход (forward-backward improvement): улучшает уже построенное расписание
//! любым алгоритмом, потому что использует только трейт `Scheduler`.

use crate::job::Operation;
use crate::priority::{PriorityKey, Tiebreak};
use crate::solver::DEFAULT_IMPROVE_ROUNDS;
use crate::schedule::Schedule;
use crate::schedulers::Scheduler;

/// Настройки двустороннего улучшения: сколько раундов и чем разрешать ничьи в каждом проходе.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImproveConfig {
    pub max_rounds: usize,
    /// Дополнительная компонента ключа в обратном проходе.
    pub backward: Tiebreak,
    /// Дополнительная компонента ключа в прямом проходе.
    pub forward: Tiebreak,
}

impl Default for ImproveConfig {
    /// Обратный проход сохраняет порядок прошлого расписания, прямой — предпочитает ближайший срок.
    fn default() -> Self {
        Self { max_rounds: DEFAULT_IMPROVE_ROUNDS, backward: Tiebreak::PreviousStart, forward: Tiebreak::DueTime }
    }
}

impl Schedule {
    /// Зеркальная задача: связи развёрнуты, времена готовности партий сброшены в 0.
    /// Расписание в ней, прочитанное с конца, — это «сдвиг всех операций как можно позже».
    fn mirrored(&self) -> Schedule {
        let mut mirror = self.clone();
        mirror.reset();
        for op in &mut mirror.operations {
            std::mem::swap(&mut op.predecessor_ids, &mut op.successor_ids);
        }
        for batch in &mut mirror.batches {
            batch.start_time = 0;
        }
        mirror
    }

    /// Один двусторонний проход: возвращает новое корректное расписание (не обязательно лучшее).
    ///
    /// 1. Назад: операции по убыванию окончания строятся тем же алгоритмом в зеркальной задаче,
    ///    так получаются самые поздние старты при неизменной длительности. Ничьи по окончанию
    ///    решает `config.backward`.
    /// 2. Вперёд: порядок самых поздних стартов становится приоритетом, и расписание строится заново
    ///    тем же алгоритмом с самым ранним временем начала. Ничьи решает `config.forward`.
    ///
    /// Главная компонента ключа в обоих проходах не зависит от настроек, поэтому порядок «правого»
    /// расписания (на нём держится гарантия «не хуже») сохраняется; настройки только разрешают ничьи.
    fn justified(&self, scheduler: &dyn Scheduler, config: &ImproveConfig) -> Result<Schedule, String> {
        let span = |op: &Operation| {
            op.scheduled_span
                .expect("justified is called on a computed schedule")
        };
        let horizon = i64::from(self.total_execute_time());

        // В зеркальной задаче раньше планируется то, что в исходном времени должно стоять позже,
        // поэтому «срочность» меняет знак.
        let backward_urgency = self.tiebreak_values(config.backward)?;
        let backward_keys: Vec<PriorityKey> = self
            .operations
            .iter()
            .zip(&backward_urgency)
            .map(|(op, &urgency)| (-i64::from(span(op).end), -urgency))
            .collect();
        let mut mirror = self.mirrored();
        mirror.run(scheduler, &backward_keys)?;

        let forward_urgency = self.tiebreak_values(config.forward)?;
        let forward_keys: Vec<PriorityKey> = mirror
            .operations
            .iter()
            .zip(&forward_urgency)
            .map(|(mirrored_op, &urgency)| {
                // В обратном времени операция занимает [s, e), в исходном — [horizon - e, horizon - s).
                (horizon - i64::from(span(mirrored_op).end), urgency)
            })
            .collect();
        let mut candidate = self.clone();
        candidate.run(scheduler, &forward_keys)?;
        Ok(candidate)
    }

    /// Улучшает уже построенное расписание повторными двусторонними проходами, пока качество
    /// растёт, но не более `max_rounds` раз. Качество — `Schedule::quality`: сначала суммарное
    /// опоздание партий, затем длительность. Принимаются только строго лучшие результаты,
    /// поэтому опоздание никогда не растёт, а при равном опоздании не растёт и длительность.
    /// Возвращает число принятых проходов.
    pub fn improve(&mut self, scheduler: &dyn Scheduler, max_rounds: usize) -> Result<usize, String> {
        self.improve_with(scheduler, &ImproveConfig { max_rounds, ..ImproveConfig::default() })
    }

    /// То же, что `improve`, но с явными настройками (число раундов и правила разрешения ничьих).
    pub fn improve_with(&mut self, scheduler: &dyn Scheduler, config: &ImproveConfig) -> Result<usize, String> {
        if self
            .operations
            .iter()
            .any(|op| !op.is_scheduled())
        {
            return Err("schedule must be computed before improving it".to_string());
        }

        let mut accepted = 0;
        while accepted < config.max_rounds {
            let candidate = self.justified(scheduler, config)?;
            if candidate.quality() >= self.quality() {
                break;
            }
            *self = candidate;
            accepted += 1;
        }
        Ok(accepted)
    }
}
