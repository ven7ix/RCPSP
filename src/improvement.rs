//! Двусторонний проход (forward-backward improvement): улучшает уже построенное расписание
//! любым алгоритмом, потому что использует только трейт `Scheduler`.

use crate::job::Operation;
use crate::priority::PriorityKey;
use crate::schedule::Schedule;
use crate::schedulers::Scheduler;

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
    ///    так получаются самые поздние старты при неизменной длительности.
    /// 2. Вперёд: порядок самых поздних стартов становится приоритетом (при равенстве — по
    ///    `due_time` партии), и расписание строится заново тем же алгоритмом с самым ранним
    ///    временем начала.
    fn justified(&self, scheduler: &dyn Scheduler) -> Result<Schedule, String> {
        let span = |op: &Operation| {
            op.scheduled_span
                .expect("justified is called on a computed schedule")
        };
        let horizon = i64::from(self.total_execute_time());

        let mirror = self.backward_pass(scheduler)?;

        let forward_keys: Vec<PriorityKey> = self
            .operations
            .iter()
            .zip(&mirror.operations)
            .map(|(op, mirrored_op)| {
                // В обратном времени операция занимает [s, e), в исходном — [horizon - e, horizon - s).
                let latest_start = horizon - i64::from(span(mirrored_op).end);
                // Среди операций с одинаковым самым поздним стартом раньше идёт та, у чьей партии
                // срок (due_time) ближе. Первая компонента не меняется, поэтому порядок правого
                // расписания (на нём держится гарантия «не хуже») сохраняется.
                let due = i64::from(self.batches[op.assigned_batch_id].due_time);
                (latest_start, due)
            })
            .collect();
        let mut candidate = self.clone();
        candidate.run(scheduler, &forward_keys)?;
        Ok(candidate)
    }

    /// Первая половина прохода: расписание зеркальной задачи (в обратном времени).
    fn backward_pass(&self, scheduler: &dyn Scheduler) -> Result<Schedule, String> {
        let span = |op: &Operation| {
            op.scheduled_span
                .expect("backward pass is called on a computed schedule")
        };
        let backward_keys: Vec<PriorityKey> = self
            .operations
            .iter()
            .map(|op| (-i64::from(span(op).end), -i64::from(span(op).start)))
            .collect();
        let mut mirror = self.mirrored();
        mirror.run(scheduler, &backward_keys)?;
        Ok(mirror)
    }

    /// Результат обратного прохода, перенесённый обратно во время исходной задачи: то же
    /// расписание, но все операции сдвинуты как можно позже. Нужен для наглядности (картинки);
    /// времена готовности партий в нём не учитываются (в зеркальной задаче они сброшены в 0).
    /// Если обратное расписание вышло длиннее исходного (бывает у Parallel), шкала берётся по
    /// нему, чтобы времена не ушли в минус.
    pub fn right_justified(&self, scheduler: &dyn Scheduler) -> Result<Schedule, String> {
        if self.operations.iter().any(|op| !op.is_scheduled()) {
            return Err("schedule must be computed before justifying it".to_string());
        }
        let mirror = self.backward_pass(scheduler)?;
        let horizon = self.total_execute_time().max(mirror.total_execute_time());
        let mut result = self.clone();
        for (op, mirrored_op) in result.operations.iter_mut().zip(&mirror.operations) {
            let m = mirrored_op.scheduled_span.expect("mirror is fully scheduled");
            op.scheduled_span = Some(crate::time::Span { start: horizon - m.end, end: horizon - m.start });
            op.assigned_resource_id = mirrored_op.assigned_resource_id;
        }
        Ok(result)
    }

    /// Улучшает уже построенное расписание повторными двусторонними проходами, пока качество
    /// растёт, но не более `max_rounds` раз. Качество — `Schedule::quality`: сначала суммарное
    /// опоздание партий, затем длительность. Принимаются только строго лучшие результаты,
    /// поэтому опоздание никогда не растёт, а при равном опоздании не растёт и длительность.
    /// Возвращает число принятых проходов.
    pub fn improve(&mut self, scheduler: &dyn Scheduler, max_rounds: usize) -> Result<usize, String> {
        if self
            .operations
            .iter()
            .any(|op| !op.is_scheduled())
        {
            return Err("schedule must be computed before improving it".to_string());
        }

        let mut accepted = 0;
        while accepted < max_rounds {
            let candidate = self.justified(scheduler)?;
            if candidate.quality() >= self.quality() {
                break;
            }
            *self = candidate;
            accepted += 1;
        }
        Ok(accepted)
    }
}
