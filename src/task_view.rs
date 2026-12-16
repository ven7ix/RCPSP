//! Визуализация условия задачи (а не её решения):
//! - граф зависимостей в SVG: слева направо по «глубине» операции, цвет — партия,
//!   красным выделен критический путь (операции без резерва, если игнорировать ресурсы);
//! - описание условий в HTML: сводка, нижние оценки длительности, таблицы групп ресурсов, партий
//!   и (для небольших задач) операций.

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::path::Path;

use crate::critical_path::CriticalPathData;
use crate::instance::save_instance_to_json;
use crate::output::RunOutput;
use crate::schedule::Schedule;
use crate::time::Time;
use crate::visualization::{batch_color, escape};

const NODE_W: f64 = 58.0;
const NODE_H: f64 = 30.0;
const X_GAP: f64 = 72.0;
const Y_GAP: f64 = 10.0;
const MARGIN: f64 = 30.0;
const LEGEND_COLUMNS: usize = 4;
const LEGEND_STEP: f64 = 330.0;
const LEGEND_ROW: f64 = 20.0;
/// Список операций в HTML приводится только для задач не больше этого размера.
const MAX_OPERATIONS_IN_TABLE: usize = 100;
const CRITICAL: &str = "#d00000";

/// Сохраняет файлы условия в `out.problem_dir`: `task.json` и `dependency_graph.svg`,
/// а при `out.describe_conditions` ещё и `conditions.html`.
pub fn save_problem_files(schedule: &Schedule, out: &RunOutput, label: &str) {
    let title = if label.is_empty() { out.task_name.clone() } else { format!("{}, {label}", out.task_name) };

    let json_path = out.problem_dir.join("task.json");
    match save_instance_to_json(schedule, &json_path) {
        Ok(()) => println!("Task saved to {}", json_path.display()),
        Err(e) => eprintln!("Failed to save task {}: {e}", json_path.display()),
    }

    let graph_path = out.problem_dir.join("dependency_graph.svg");
    match schedule
        .render_dependency_graph(&title)
        .and_then(|svg| std::fs::write(&graph_path, svg).map_err(|e| e.to_string()))
    {
        Ok(()) => println!("Dependency graph saved to {}", graph_path.display()),
        Err(e) => eprintln!("Failed to save dependency graph {}: {e}", graph_path.display()),
    }

    if out.describe_conditions {
        let html_path = out.problem_dir.join("conditions.html");
        match schedule
            .render_conditions(&title, &out.description)
            .and_then(|html| std::fs::write(&html_path, html).map_err(|e| e.to_string()))
        {
            Ok(()) => println!("Task conditions saved to {}", html_path.display()),
            Err(e) => eprintln!("Failed to save task conditions {}: {e}", html_path.display()),
        }
    }
}

impl Schedule {
    /// Рисует граф зависимостей и сохраняет в SVG-файл.
    pub fn save_dependency_graph_svg(&self, path: impl AsRef<Path>, title: &str) -> Result<(), String> {
        let svg = self.render_dependency_graph(title)?;
        std::fs::write(path, svg).map_err(|e| e.to_string())
    }

    /// Слой каждой операции — длина самого длинного пути (в связях) до неё.
    /// `Err`, если в графе есть цикл.
    fn dependency_layers(&self) -> Result<Vec<usize>, String> {
        let mut remaining = self.predecessor_counts();
        let mut layer = vec![0; remaining.len()];
        let mut queue: VecDeque<usize> = (0..remaining.len())
            .filter(|&id| remaining[id] == 0)
            .collect();
        let mut processed = 0;

        while let Some(id) = queue.pop_front() {
            processed += 1;
            for &successor in &self.operations[id].successor_ids {
                layer[successor] = layer[successor].max(layer[id] + 1);
                remaining[successor] -= 1;
                if remaining[successor] == 0 {
                    queue.push_back(successor);
                }
            }
        }
        if processed == layer.len() { Ok(layer) } else { Err("cycle detected in precedence graph".to_string()) }
    }

    /// Столбцы графа: порядок операций внутри слоя подбирается усреднением положений соседей
    /// (барицентрическая эвристика), чтобы связи пересекались реже.
    fn ordered_columns(&self, layer: &[usize]) -> Vec<Vec<usize>> {
        let depth = layer.iter().max().map_or(0, |&m| m + 1);
        let mut columns: Vec<Vec<usize>> = vec![Vec::new(); depth];
        for (id, &l) in layer.iter().enumerate() {
            columns[l].push(id);
        }

        let mut position = vec![0.0_f64; layer.len()];
        let refresh = |column: &[usize], position: &mut [f64]| {
            for (index, &id) in column.iter().enumerate() {
                position[id] = (index as f64 + 0.5) / column.len() as f64;
            }
        };
        for column in &columns {
            refresh(column, &mut position);
        }

        for sweep in 0..8 {
            let downwards = sweep % 2 == 0;
            let order: Vec<usize> = if downwards { (1..depth).collect() } else { (0..depth.saturating_sub(1)).rev().collect() };
            for l in order {
                let mut keyed: Vec<(f64, usize)> = columns[l]
                    .iter()
                    .map(|&id| {
                        let op = &self.operations[id];
                        let neighbours = if downwards { &op.predecessor_ids } else { &op.successor_ids };
                        let key = if neighbours.is_empty() { position[id] } else { neighbours.iter().map(|&n| position[n]).sum::<f64>() / neighbours.len() as f64 };
                        (key, id)
                    })
                    .collect();
                keyed.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
                columns[l] = keyed.into_iter().map(|(_, id)| id).collect();
                refresh(&columns[l], &mut position);
            }
        }
        columns
    }

    pub(crate) fn render_dependency_graph(&self, title: &str) -> Result<String, String> {
        let layer = self.dependency_layers()?;
        let data = self.compute_critical_path_data()?;
        let columns = self.ordered_columns(&layer);
        let batch_count = self.batches.len();

        let (pitch_x, pitch_y) = (NODE_W + X_GAP, NODE_H + Y_GAP);
        let tallest = columns.iter().map(Vec::len).max().unwrap_or(0);
        let legend_rows = batch_count.div_ceil(LEGEND_COLUMNS);
        let top = 96.0 + legend_rows as f64 * LEGEND_ROW;
        let graph_width = (columns.len() as f64 * pitch_x - X_GAP).max(0.0);
        let width = (graph_width + 2.0 * MARGIN).max(LEGEND_COLUMNS as f64 * LEGEND_STEP);
        let height = top + tallest as f64 * pitch_y + MARGIN;

        // Левый верхний угол каждого узла; столбцы центрируются по вертикали.
        let mut corner = vec![(0.0, 0.0); self.operations.len()];
        for (l, column) in columns.iter().enumerate() {
            let offset = (tallest - column.len()) as f64 * pitch_y / 2.0;
            for (index, &id) in column.iter().enumerate() {
                corner[id] = (MARGIN + l as f64 * pitch_x, top + offset + index as f64 * pitch_y);
            }
        }

        let edge_count: usize = self.operations.iter().map(|op| op.successor_ids.len()).sum();
        let project_end = data.earliest_finish.iter().copied().max().unwrap_or(0);

        let mut svg = String::new();
        let _ = writeln!(svg, r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}" font-family="sans-serif" font-size="11">"#);
        let _ = writeln!(svg, r##"<defs><marker id="arrow" viewBox="0 0 8 8" refX="7" refY="4" markerWidth="7" markerHeight="7" orient="auto"><path d="M0,0 L8,4 L0,8 z" fill="#8a8a8a"/></marker><marker id="arrow-critical" viewBox="0 0 8 8" refX="7" refY="4" markerWidth="7" markerHeight="7" orient="auto"><path d="M0,0 L8,4 L0,8 z" fill="{CRITICAL}"/></marker></defs>"##);
        let _ = writeln!(svg, r#"<rect width="100%" height="100%" fill="white"/>"#);
        let _ = writeln!(svg, r#"<text x="{MARGIN}" y="24" font-size="15" font-weight="bold">Граф зависимостей: {}</text>"#, escape(title));
        let _ = writeln!(svg, r#"<text x="{MARGIN}" y="44">операций: {}, связей: {edge_count}, критический путь без учёта ресурсов: {project_end}</text>"#, self.operations.len());
        let _ = writeln!(svg, r#"<text x="{MARGIN}" y="62">Узел: номер операции, ниже «d» — длительность и «G» — группа ресурсов. Стрелка a → b: a должна закончиться до начала b.</text>"#);
        let _ = writeln!(svg, r#"<text x="{MARGIN}" y="80" fill="{CRITICAL}">Красная рамка и стрелки — критический путь (резерв 0).</text>"#);
        for batch in &self.batches {
            let (column, row) = (batch.id % LEGEND_COLUMNS, batch.id / LEGEND_COLUMNS);
            let (lx, ly) = (MARGIN + column as f64 * LEGEND_STEP, 96.0 + row as f64 * LEGEND_ROW);
            let _ = writeln!(svg, r##"<rect x="{lx}" y="{0}" width="12" height="12" fill="{1}" stroke="#666" stroke-width="0.5"/><text x="{2}" y="{ly}">партия {3} (старт {4}, срок {5}, приоритет {6})</text>"##, ly - 10.0, batch_color(batch.id, batch_count), lx + 18.0, batch.id, batch.start_time, batch.due_time, batch.priority);
        }

        // Связи: сначала обычные, затем критические, чтобы красные не терялись.
        for critical_pass in [false, true] {
            for op in &self.operations {
                for &successor in &op.successor_ids {
                    let critical = is_critical_edge(&data, op.id, successor);
                    if critical != critical_pass {
                        continue;
                    }
                    let (x1, y1) = (corner[op.id].0 + NODE_W, corner[op.id].1 + NODE_H / 2.0);
                    let (x2, y2) = (corner[successor].0, corner[successor].1 + NODE_H / 2.0);
                    let bend = ((x2 - x1) / 2.0).max(20.0);
                    let (stroke, marker, width_attr, opacity) = if critical { (CRITICAL, "arrow-critical", 1.8, 0.9) } else { ("#8a8a8a", "arrow", 1.0, 0.55) };
                    let _ = writeln!(svg, r#"<path d="M{x1} {y1} C{0} {y1}, {1} {y2}, {x2} {y2}" fill="none" stroke="{stroke}" stroke-width="{width_attr}" stroke-opacity="{opacity}" marker-end="url(#{marker})"/>"#, x1 + bend, x2 - bend);
                }
            }
        }

        // Узлы.
        for op in &self.operations {
            let (x, y) = corner[op.id];
            let critical = data.float[op.id] == 0;
            let (stroke, stroke_width) = if critical { (CRITICAL, 2.0) } else { ("#666", 0.6) };
            let _ = writeln!(svg, r##"<g><title>операция {id}: длительность {dur}, партия {batch} (срок {due}), группа ресурсов {group}; самый ранний старт {es}, самый поздний {ls}, резерв {float}; предшественники: {preds:?}; последователи: {succs:?}</title><rect x="{x}" y="{y}" width="{NODE_W}" height="{NODE_H}" rx="5" fill="{fill}" stroke="{stroke}" stroke-width="{stroke_width}"/><text x="{cx}" y="{ty1}" text-anchor="middle" font-weight="bold" fill="#222">{id}</text><text x="{cx}" y="{ty2}" text-anchor="middle" font-size="9" fill="#444">d{dur} · G{group}</text></g>"##, id = op.id, dur = op.duration, batch = op.assigned_batch_id, due = self.batches[op.assigned_batch_id].due_time, group = op.assigned_resource_group_id, es = data.earliest_start[op.id], ls = data.latest_start[op.id], float = data.float[op.id], preds = op.predecessor_ids, succs = op.successor_ids, fill = batch_color(op.assigned_batch_id, batch_count), cx = x + NODE_W / 2.0, ty1 = y + 13.0, ty2 = y + 24.0);
        }

        svg.push_str("</svg>\n");
        Ok(svg)
    }

    /// HTML-страница с условиями: сводка, нижние оценки, таблицы групп, партий и операций.
    pub(crate) fn render_conditions(&self, title: &str, description: &str) -> Result<String, String> {
        let data = self.compute_critical_path_data()?;
        let critical_path = data.earliest_finish.iter().copied().max().unwrap_or(0);
        let edge_count: usize = self.operations.iter().map(|op| op.successor_ids.len()).sum();

        // Загрузка групп ресурсов: сколько работы приходится на группу и за сколько её можно выполнить.
        let group_stats: Vec<(usize, Time, Option<Time>)> = self
            .resource_groups
            .iter()
            .map(|group| {
                let ops = self.operations.iter().filter(|op| op.assigned_resource_group_id == group.id);
                let (count, work) = ops.fold((0, 0), |(count, work), op| (count + 1, work + op.duration));
                let size = group.resources.len() as Time;
                (count, work, if size == 0 { None } else { Some(work.div_ceil(size)) })
            })
            .collect();
        let load_bound = group_stats.iter().filter_map(|&(_, _, bound)| bound).max().unwrap_or(0);
        let lower_bound = critical_path.max(load_bound);

        let mut html = String::new();
        let _ = writeln!(html, "<!DOCTYPE html>\n<html lang=\"ru\"><head><meta charset=\"utf-8\"><title>Условия задачи: {}</title>", escape(title));
        html.push_str("<style>body{font-family:sans-serif;margin:24px;color:#222;max-width:1100px}table{border-collapse:collapse;margin:8px 0 24px}th,td{border:1px solid #ccc;padding:4px 10px;text-align:right}th{background:#f2f2f2}td.l,th.l{text-align:left}.bad{color:#d00000;font-weight:bold}.ok{color:#1a7f37}.swatch{display:inline-block;width:12px;height:12px;border:1px solid #666;vertical-align:middle;margin-right:6px}.note{color:#555}</style></head><body>\n");
        let _ = writeln!(html, "<h1>Условия задачи: {}</h1>\n<p class=\"note\">{}</p>", escape(title), escape(description));

        let _ = writeln!(html, "<h2>Сводка</h2>\n<table><tr><td class=\"l\">Операций</td><td>{}</td></tr><tr><td class=\"l\">Связей (предшествований)</td><td>{edge_count}</td></tr><tr><td class=\"l\">Партий</td><td>{}</td></tr><tr><td class=\"l\">Групп ресурсов</td><td>{}</td></tr><tr><td class=\"l\">Суммарная длительность операций</td><td>{}</td></tr><tr><td class=\"l\">Критический путь (без учёта ресурсов)</td><td>{critical_path}</td></tr><tr><td class=\"l\">Нижняя оценка по загрузке ресурсов</td><td>{load_bound}</td></tr><tr><td class=\"l\"><b>Нижняя оценка длительности расписания</b></td><td><b>{lower_bound}</b></td></tr></table>", self.operations.len(), self.batches.len(), self.resource_groups.len(), self.operations.iter().map(|op| u64::from(op.duration)).sum::<u64>());
        let _ = writeln!(html, "<p class=\"note\">Нижняя оценка — максимум из критического пути и загрузки самой нагруженной группы (работа группы ÷ число её ресурсов, с округлением вверх). Реальная длительность не может быть меньше.</p>");

        html.push_str("<h2>Группы ресурсов</h2>\n<table><tr><th class=\"l\">Группа</th><th>Ресурсов</th><th>Операций</th><th>Суммарная работа</th><th>Минимум по загрузке</th></tr>\n");
        for (group, &(count, work, bound)) in self.resource_groups.iter().zip(&group_stats) {
            let bound = bound.map_or_else(|| "<span class=\"bad\">нет ресурсов</span>".to_string(), |b| b.to_string());
            let _ = writeln!(html, "<tr><td class=\"l\">G{}</td><td>{}</td><td>{count}</td><td>{work}</td><td>{bound}</td></tr>", group.id, group.resources.len());
        }
        html.push_str("</table>\n");

        html.push_str("<h2>Партии</h2>\n<table><tr><th class=\"l\">Партия</th><th>Старт</th><th>Срок</th><th>Приоритет</th><th>Операций</th><th>Суммарная работа</th><th>Раньше закончить нельзя</th><th class=\"l\">Срок достижим</th></tr>\n");
        for batch in &self.batches {
            let ops: Vec<_> = self
                .operations
                .iter()
                .filter(|op| op.assigned_batch_id == batch.id)
                .collect();
            let work: u64 = ops.iter().map(|op| u64::from(op.duration)).sum();
            let earliest_end = ops.iter().map(|op| data.earliest_finish[op.id]).max().unwrap_or(0);
            let reachable = if earliest_end <= batch.due_time { "<span class=\"ok\">да</span>".to_string() } else { format!("<span class=\"bad\">нет, не раньше {earliest_end}</span>") };
            let _ = writeln!(html, "<tr><td class=\"l\"><span class=\"swatch\" style=\"background:{}\"></span>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{work}</td><td>{earliest_end}</td><td class=\"l\">{reachable}</td></tr>", batch_color(batch.id, self.batches.len()), batch.id, batch.start_time, batch.due_time, batch.priority, ops.len());
        }
        html.push_str("</table>\n<p class=\"note\">«Срок достижим» проверяет лишь связи и старты партий. «Да» не гарантирует, что ресурсы позволят уложиться, а «нет» значит, что срок нарушится при любом расписании.</p>\n");

        html.push_str("<h2>Операции</h2>\n");
        if self.operations.len() > MAX_OPERATIONS_IN_TABLE {
            let _ = writeln!(html, "<p class=\"note\">Операций больше {MAX_OPERATIONS_IN_TABLE}, список не приводится. Все операции есть в task.json, структуру показывает dependency_graph.svg.</p>");
        } else {
            html.push_str("<table><tr><th class=\"l\">№</th><th>Длительность</th><th>Партия</th><th>Группа</th><th class=\"l\">Предшественники</th><th>Ранний старт</th><th>Поздний старт</th><th>Резерв</th></tr>\n");
            for op in &self.operations {
                let preds = if op.predecessor_ids.is_empty() { "—".to_string() } else { op.predecessor_ids.iter().map(usize::to_string).collect::<Vec<_>>().join(", ") };
                let float_class = if data.float[op.id] == 0 { " class=\"bad\"" } else { "" };
                let _ = writeln!(html, "<tr><td class=\"l\">{}</td><td>{}</td><td>{}</td><td>G{}</td><td class=\"l\">{preds}</td><td>{}</td><td>{}</td><td{float_class}>{}</td></tr>", op.id, op.duration, op.assigned_batch_id, op.assigned_resource_group_id, data.earliest_start[op.id], data.latest_start[op.id], data.float[op.id]);
            }
            html.push_str("</table>\n<p class=\"note\">Резерв 0 (красным) — операция на критическом пути без учёта ресурсов.</p>\n");
        }

        html.push_str("</body></html>\n");
        Ok(html)
    }
}

/// Связь критическая, если обе операции без резерва и `a` определяет ранний старт `b`.
fn is_critical_edge(data: &CriticalPathData, from: usize, to: usize) -> bool {
    data.float[from] == 0 && data.float[to] == 0 && data.earliest_finish[from] == data.earliest_start[to]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::job::{Batch, Operation};
    use crate::worker::ResourceGroup;

    /// 0 → 1 → 3, 0 → 2 → 3: ромб; операция 2 короче, поэтому имеет резерв.
    fn diamond() -> Schedule {
        let mut schedule = Schedule::new();
        schedule.add_resource_group(ResourceGroup::new(0, 2));
        schedule.add_batch(Batch::new(0, 0, 5, 1));
        for (id, duration) in [3, 4, 1, 2].into_iter().enumerate() {
            schedule.add_operation(Operation::new(id, duration, 0, 0));
        }
        for (from, to) in [(0, 1), (0, 2), (1, 3), (2, 3)] {
            schedule.add_precedence(from, to);
        }
        schedule
    }

    #[test]
    fn layers_follow_the_longest_path() {
        let layer = diamond().dependency_layers().unwrap();
        assert_eq!(layer, vec![0, 1, 1, 2]);
    }

    #[test]
    fn graph_shows_every_operation_and_edge_and_marks_the_critical_path() {
        let svg = diamond().render_dependency_graph("ромб <1>").unwrap();

        assert_eq!(svg.matches("<title>операция").count(), 4);
        assert_eq!(svg.matches("marker-end").count(), 4);
        assert!(svg.contains("ромб &lt;1&gt;"), "title must be escaped");
        // Критический путь 0 → 1 → 3: три узла и две связи; операция 2 имеет резерв.
        assert_eq!(svg.matches(r##"stroke="#d00000" stroke-width="2""##).count(), 3);
        assert_eq!(svg.matches(r#"marker-end="url(#arrow-critical)""#).count(), 2);
    }

    #[test]
    fn cycle_is_an_error_not_a_panic() {
        let mut schedule = diamond();
        schedule.add_precedence(3, 0);
        assert!(schedule.render_dependency_graph("цикл").is_err());
        assert!(schedule.render_conditions("цикл", "").is_err());
    }

    #[test]
    fn conditions_report_bounds_and_unreachable_deadlines() {
        let schedule = diamond(); // критический путь 3 + 4 + 2 = 9, срок 5
        let html = schedule.render_conditions("ромб", "тестовая задача").unwrap();

        assert!(html.contains("тестовая задача"));
        assert!(html.contains("<td><b>9</b></td>"), "lower bound must be the critical path");
        assert!(html.contains("нет, не раньше 9"), "deadline 5 is unreachable");
        assert_eq!(html.matches("<tr><td class=\"l\">G0</td>").count(), 1);
    }

    #[test]
    fn large_tasks_do_not_list_operations() {
        let mut schedule = Schedule::new();
        schedule.add_resource_group(ResourceGroup::new(0, 1));
        schedule.add_batch(Batch::new(0, 0, 0, 0));
        for id in 0..=MAX_OPERATIONS_IN_TABLE {
            schedule.add_operation(Operation::new(id, 1, 0, 0));
        }
        let html = schedule.render_conditions("большая", "").unwrap();
        assert!(html.contains("список не приводится"));
    }

    #[test]
    fn empty_task_does_not_break_rendering() {
        let mut schedule = Schedule::new();
        schedule.add_batch(Batch::new(0, 0, 0, 0));
        assert!(schedule.render_dependency_graph("пусто").unwrap().contains("</svg>"));
        assert!(schedule.render_conditions("пусто", "").unwrap().contains("</html>"));
    }
}
