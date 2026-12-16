//! Описание конкретной задачи в JSON: вместо случайной генерации (`schedule_generator`)
//! задачу можно задать явно, загрузить из файла и сохранить обратно.
//!
//! ```json
//! {
//!   "resource_groups": [2, 1],
//!   "batches": [{ "start_time": 0, "due_time": 20, "priority": 1 }],
//!   "operations": [
//!     { "name": "A", "duration": 4, "batch": 0, "group": 0 },
//!     { "name": "B", "duration": 3, "batch": 0, "group": 1 }
//!   ],
//!   "precedences": [[0, 1]]
//! }
//! ```
//!
//! Номера в `batch`, `group` и `precedences` — индексы в соответствующих списках (с нуля);
//! связь `[a, b]` значит «операция `a` заканчивается до начала `b`».

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::job::{Batch, Operation};
use crate::schedule::Schedule;
use crate::time::Time;
use crate::worker::ResourceGroup;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatchSpec {
    /// Раньше этого момента операции партии начинаться не могут.
    #[serde(default)]
    pub start_time: Time,
    /// Срок партии: влияет на приоритеты и на подсчёт опозданий.
    #[serde(default)]
    pub due_time: Time,
    /// Приоритет партии (меньше — важнее).
    #[serde(default)]
    pub priority: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OperationSpec {
    /// Необязательное имя для вывода (само расписанием не используется).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub duration: Time,
    pub batch: usize,
    pub group: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Instance {
    /// Размеры групп ресурсов: `[2, 1, 3]` — три группы из 2, 1 и 3 одинаковых ресурсов.
    pub resource_groups: Vec<usize>,
    pub batches: Vec<BatchSpec>,
    pub operations: Vec<OperationSpec>,
    #[serde(default)]
    pub precedences: Vec<(usize, usize)>,
    /// Зерно стратегии `Random`.
    #[serde(default)]
    pub random_seed: u64,
}

impl Instance {
    pub fn from_json(json: &str) -> Result<Self, String> {
        serde_json::from_str(json).map_err(|e| format!("invalid instance JSON: {e}"))
    }

    /// Проверяет индексы и собирает задачу.
    pub fn to_schedule(&self) -> Result<Schedule, String> {
        if self.batches.is_empty() {
            return Err("instance has no batches".to_string());
        }

        let mut schedule = Schedule::new();
        schedule.random_seed = self.random_seed;
        for (id, &size) in self.resource_groups.iter().enumerate() {
            schedule.add_resource_group(ResourceGroup::new(id, size));
        }
        for (id, spec) in self.batches.iter().enumerate() {
            schedule.add_batch(Batch::new(id, spec.start_time, spec.due_time, spec.priority));
        }
        for (id, spec) in self.operations.iter().enumerate() {
            if spec.batch >= self.batches.len() {
                return Err(format!("operation {id}: batch {} does not exist ({} batches)", spec.batch, self.batches.len()));
            }
            if spec.group >= self.resource_groups.len() {
                return Err(format!("operation {id}: resource group {} does not exist ({} groups)", spec.group, self.resource_groups.len()));
            }
            schedule.add_operation(Operation::new(id, spec.duration, spec.batch, spec.group));
            schedule.batches[spec.batch].operation_ids.push(id);
        }
        for &(from, to) in &self.precedences {
            let count = self.operations.len();
            if from >= count || to >= count {
                return Err(format!("precedence [{from}, {to}]: operation does not exist ({count} operations)"));
            }
            if from == to {
                return Err(format!("precedence [{from}, {to}]: operation cannot precede itself"));
            }
            schedule.add_precedence(from, to);
        }
        Ok(schedule)
    }
}

impl Schedule {
    /// Описание задачи (без результата планирования), по которому её можно восстановить.
    pub fn to_instance(&self) -> Instance {
        Instance {
            resource_groups: self
                .resource_groups
                .iter()
                .map(|group| group.resources.len())
                .collect(),
            batches: self
                .batches
                .iter()
                .map(|batch| BatchSpec { start_time: batch.start_time, due_time: batch.due_time, priority: batch.priority })
                .collect(),
            operations: self
                .operations
                .iter()
                .map(|op| OperationSpec { name: None, duration: op.duration, batch: op.assigned_batch_id, group: op.assigned_resource_group_id })
                .collect(),
            precedences: self
                .operations
                .iter()
                .flat_map(|op| {
                    op.successor_ids
                        .iter()
                        .map(move |&successor| (op.id, successor))
                })
                .collect(),
            random_seed: self.random_seed,
        }
    }
}

pub fn load_instance_from_json(path: &Path) -> Result<Schedule, Box<dyn std::error::Error>> {
    let json = std::fs::read_to_string(path)?;
    Ok(Instance::from_json(&json)?.to_schedule()?)
}

pub fn save_instance_to_json(schedule: &Schedule, path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let json = serde_json::to_string_pretty(&schedule.to_instance())?;
    std::fs::write(path, json + "\n")?;
    Ok(())
}
