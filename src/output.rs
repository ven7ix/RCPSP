//! Куда программа складывает результаты запуска.
//!
//! ```text
//! <папка вывода>/<имя задачи>/
//!     solution/   лидерборды и диаграммы расписаний
//!     problem/    условие задачи: task.json, граф зависимостей, (по желанию) описание условий
//! ```
//!
//! Имя папки задаёт, для какой задачи сгенерированы файлы; то же описание пишется в заголовки
//! лидербордов и в названия диаграмм.

use std::path::{Path, PathBuf};

pub const DEFAULT_OUTPUT_DIR: &str = "output";

pub struct RunOutput {
    /// Короткое имя задачи (имя папки).
    pub task_name: String,
    /// Подробное описание: откуда задача, какие сиды.
    pub description: String,
    pub solution_dir: PathBuf,
    pub problem_dir: PathBuf,
    /// Рисовать ли подробное описание условий (`conditions.html`), а не только граф.
    pub describe_conditions: bool,
}

impl RunOutput {
    /// Создаёт `<base>/<имя задачи>/solution` и `<base>/<имя задачи>/problem`.
    pub fn new(base: &Path, task_name: &str, description: String, describe_conditions: bool) -> std::io::Result<Self> {
        let task_name = sanitize_name(task_name);
        let root = base.join(&task_name);
        let (solution_dir, problem_dir) = (root.join("solution"), root.join("problem"));
        std::fs::create_dir_all(&solution_dir)?;
        std::fs::create_dir_all(&problem_dir)?;
        Ok(Self { task_name, description, solution_dir, problem_dir, describe_conditions })
    }
}

/// Оставляет в имени только буквы, цифры, `-`, `_` и `.`, чтобы оно годилось для имени папки.
pub fn sanitize_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if c.is_alphanumeric() || matches!(c, '-' | '_' | '.') { c } else { '_' })
        .collect();
    let cleaned = cleaned.trim_matches('.').to_string();
    if cleaned.is_empty() { "task".to_string() } else { cleaned }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_safe_for_folders() {
        assert_eq!(sanitize_name("a_two_machines"), "a_two_machines");
        assert_eq!(sanitize_name("my task/v2:final"), "my_task_v2_final");
        assert_eq!(sanitize_name(".."), "task");
        assert_eq!(sanitize_name(""), "task");
    }

    #[test]
    fn creates_solution_and_problem_folders() {
        let base = std::env::temp_dir().join("rcpsp_output_test");
        std::fs::remove_dir_all(&base).ok();

        let out = RunOutput::new(&base, "demo task", "тест".to_string(), false).unwrap();

        assert!(out.solution_dir.ends_with("demo_task/solution") && out.solution_dir.is_dir());
        assert!(out.problem_dir.ends_with("demo_task/problem") && out.problem_dir.is_dir());
        std::fs::remove_dir_all(&base).ok();
    }
}
