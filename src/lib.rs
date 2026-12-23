//! Планирование RCPSP: данные задачи, алгоритмы построения расписания и их сравнение.
//!
//! - `schedule` — структура задачи/расписания и общие шаги планирования;
//! - `schedulers` — алгоритмы построения расписания (трейт `Scheduler`, серийный и параллельный);
//! - `priority` — правила приоритета (`SortStrategy`);
//! - `critical_path` — критический путь;
//! - `improvement` — двусторонний проход, улучшающий готовое расписание;
//! - `solver` — удобные точки входа (`compute`, `compute_improved`, `find_best`);
//! - `leaderboard` — сравнение стратегий и алгоритмов на множестве сидов;
//! - `study` — исследование улучшения расписания на множестве сидов;
//! - `charts` — столбчатые диаграммы лидербордов в формате SVG;
//! - `visualization` — диаграмма Ганта расписания в формате SVG;
//! - `instance` — задача из JSON-файла вместо случайной генерации;
//! - `output` — папки результатов запуска (`solution/` и `problem/`);
//! - `task_view` — граф зависимостей и описание условий задачи;
//! - `schedule_generator` — генерация случайной задачи.

pub mod charts;
pub mod critical_path;
pub mod improvement;
pub mod indices;
pub mod instance;
pub mod job;
pub mod leaderboard;
pub mod output;
pub mod priority;
pub mod schedule;
pub mod schedule_generator;
pub mod schedulers;
pub mod solver;
pub mod study;
pub mod task_view;
pub mod time;
pub mod visualization;
pub mod worker;
