//! Диаграмма Ганта готового расписания в формате SVG (без внешних зависимостей).
//!
//! Одна строка — один ресурс, цвет прямоугольника — партия, красная рамка — операция закончилась
//! позже срока своей партии. Пунктирные линии отмечают сроки партий.

use std::fmt::Write as _;

use crate::schedule::Schedule;
use crate::time::Time;

const LEFT: f64 = 90.0;
const RIGHT: f64 = 30.0;
const ROW_HEIGHT: f64 = 28.0;
const BAR_PADDING: f64 = 3.0;
const PLOT_WIDTH: f64 = 1400.0;
const LEGEND_ROW: f64 = 20.0;
/// Ширина одной цифры в подписи и поля вокруг номера операции.
const DIGIT_WIDTH: f64 = 6.5;
const LABEL_MARGIN: f64 = 4.0;

pub(crate) fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Цвет партии: оттенки равномерно распределены по кругу.
pub(crate) fn batch_color(batch: usize, batch_count: usize) -> String {
    let hue = 360 * batch / batch_count.max(1);
    format!("hsl({hue}, 60%, 72%)")
}

pub(crate) fn batch_line_color(batch: usize, batch_count: usize) -> String {
    let hue = 360 * batch / batch_count.max(1);
    format!("hsl({hue}, 70%, 38%)")
}

/// Шаг делений оси: 1, 2, 5, 10, 20, 50, ... так, чтобы делений было не больше ~25.
fn tick_step(horizon: Time) -> Time {
    let mut step = 1;
    loop {
        for factor in [1, 2, 5] {
            if horizon / (step * factor) <= 25 {
                return step * factor;
            }
        }
        step *= 10;
    }
}

const HEADER_LINE: f64 = 18.0;
/// Место над областью строк: заголовок диаграммы и подписи сроков.
const PANEL_HEAD: f64 = 34.0;
/// Место под областью строк: подписи времени.
const PANEL_FOOT: f64 = 26.0;

/// Одна диаграмма: расписание и (необязательный) заголовок над ним.
struct Panel<'a> {
    heading: Option<&'a str>,
    schedule: &'a Schedule,
}

impl Schedule {
    /// Рисует расписание и сохраняет его в SVG-файл. `title` попадает в заголовок картинки.
    /// Расписание должно быть построено: непоставленные операции не рисуются.
    pub fn save_svg(&self, path: impl AsRef<std::path::Path>, title: &str) -> std::io::Result<()> {
        std::fs::write(path, self.render_svg(title))
    }

    /// Рисует три расписания одной задачи друг под другом на общей шкале времени:
    /// `self` — исходное, `backward` — результат обратного прохода (всё сдвинуто как можно
    /// позже), `improved` — итог улучшения. Так видно, как работает алгоритм.
    pub fn save_comparison_svg(&self, backward: &Schedule, improved: &Schedule, path: impl AsRef<std::path::Path>, title: &str) -> std::io::Result<()> {
        std::fs::write(path, self.render_comparison_svg(backward, improved, title))
    }

    fn render_svg(&self, title: &str) -> String {
        render_panels(title, &[Panel { heading: None, schedule: self }], &[])
    }

    fn render_comparison_svg(&self, backward: &Schedule, improved: &Schedule, title: &str) -> String {
        let change = |before: f64, after: f64| format!("{before} → {after}");
        let (before_time, after_time) = (self.total_execute_time(), improved.total_execute_time());
        let note = format!(
            "Изменение: длительность {} ({:+}), суммарное опоздание {}, максимальное опоздание {}",
            change(f64::from(before_time), f64::from(after_time)),
            i64::from(after_time) - i64::from(before_time),
            change(self.total_tardiness() as f64, improved.total_tardiness() as f64),
            change(f64::from(self.max_tardiness()), f64::from(improved.max_tardiness())),
        );
        let panels = [
            Panel { heading: Some("До улучшения"), schedule: self },
            Panel { heading: Some("Обратное расписание (1-й проход: всё сдвинуто как можно позже)"), schedule: backward },
            Panel { heading: Some("После улучшения"), schedule: improved },
        ];
        render_panels(title, &panels, &[note])
    }
}

/// Рисует одну или несколько диаграмм одной задачи на общей шкале времени.
/// Группы ресурсов, партии и легенда берутся из первого расписания.
fn render_panels(title: &str, panels: &[Panel], notes: &[String]) -> String {
    let first = panels[0].schedule;
    let batch_count = first.batches.len();
    let horizon = panels
        .iter()
        .flat_map(|panel| {
            let due = panel.schedule.batches.iter().map(|b| b.due_time).max().unwrap_or(0);
            [panel.schedule.total_execute_time(), due]
        })
        .max()
        .unwrap_or(1)
        .max(1);
    let scale = PLOT_WIDTH / f64::from(horizon);
    let x = |time: Time| LEFT + f64::from(time) * scale;

    // Строки: (группа, ресурс) в порядке номеров.
    let rows: Vec<(usize, usize)> = first
        .resource_groups
        .iter()
        .flat_map(|group| (0..group.resources.len()).map(move |resource| (group.id, resource)))
        .collect();
    let plot_height = rows.len() as f64 * ROW_HEIGHT;

    let header_lines = (panels.len() + notes.len()) as f64;
    let header_bottom = 34.0 + HEADER_LINE * header_lines;
    let block = PANEL_HEAD + plot_height + PANEL_FOOT;
    let legend_top = header_bottom + panels.len() as f64 * block + 14.0;
    let height = legend_top + (batch_count as f64 + 1.0) * LEGEND_ROW + 10.0;
    let width = LEFT + PLOT_WIDTH + RIGHT;

    let mut svg = String::new();
    let _ = writeln!(svg, r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}" font-family="sans-serif" font-size="11">"#);
    let _ = writeln!(svg, r#"<rect width="100%" height="100%" fill="white"/>"#);
    let _ = writeln!(svg, r#"<text x="{LEFT}" y="22" font-size="15" font-weight="bold">{}</text>"#, escape(title));

    let mut line_y = 42.0;
    for panel in panels {
        let prefix = panel.heading.map_or(String::new(), |h| format!("{h}: "));
        let _ = writeln!(svg, r#"<text x="{LEFT}" y="{line_y}">{}длительность {}, суммарное опоздание партий {}, максимальное {}</text>"#, escape(&prefix), panel.schedule.total_execute_time(), panel.schedule.total_tardiness(), panel.schedule.max_tardiness());
        line_y += HEADER_LINE;
    }
    for note in notes {
        let _ = writeln!(svg, r#"<text x="{LEFT}" y="{line_y}" font-weight="bold">{}</text>"#, escape(note));
        line_y += HEADER_LINE;
    }

    for (index, panel) in panels.iter().enumerate() {
        let top = header_bottom + index as f64 * block + PANEL_HEAD;
        if let Some(heading) = panel.heading {
            let _ = writeln!(svg, r#"<text x="{LEFT}" y="{0}" font-size="13" font-weight="bold">{1}</text>"#, top - 22.0, escape(heading));
        }
        draw_panel(&mut svg, panel.schedule, &rows, top, horizon, &x, scale);
    }

    // Легенда: опоздание каждой партии во всех расписаниях по порядку («до → после»).
    let tardiness: Vec<Vec<Time>> = panels.iter().map(|p| p.schedule.batch_tardiness()).collect();
    let _ = writeln!(svg, r#"<text x="{LEFT}" y="{legend_top}" font-weight="bold">Партии (красная рамка — операция закончилась позже срока партии)</text>"#);
    for batch in &first.batches {
        let y = legend_top + (batch.id as f64 + 1.0) * LEGEND_ROW;
        let late = tardiness.iter().map(|t| t[batch.id].to_string()).collect::<Vec<_>>().join(" → ");
        let _ = writeln!(svg, r##"<rect x="{LEFT}" y="{0}" width="14" height="14" fill="{1}" stroke="#666" stroke-width="0.5"/>"##, y - 11.0, batch_color(batch.id, batch_count));
        let _ = writeln!(svg, r#"<text x="{0}" y="{y}">партия {1}: старт {2}, срок {3}, приоритет {4}, опоздание {late}</text>"#, LEFT + 22.0, batch.id, batch.start_time, batch.due_time, batch.priority);
    }

    svg.push_str("</svg>\n");
    svg
}

/// Сетка времени, строки ресурсов, операции и линии сроков одного расписания.
/// `top` — верхний край области строк, `x` переводит время в координату.
fn draw_panel(svg: &mut String, schedule: &Schedule, rows: &[(usize, usize)], top: f64, horizon: Time, x: &dyn Fn(Time) -> f64, scale: f64) {
    let batch_count = schedule.batches.len();
    let plot_height = rows.len() as f64 * ROW_HEIGHT;
    let row_index = |group: usize, resource: usize| rows.iter().position(|&r| r == (group, resource));

    // Сетка и подписи времени.
    let step = tick_step(horizon);
    let mut tick = 0;
    while tick <= horizon {
        let _ = writeln!(svg, r##"<line x1="{0}" y1="{top}" x2="{0}" y2="{1}" stroke="#e3e3e3"/>"##, x(tick), top + plot_height);
        let _ = writeln!(svg, r##"<text x="{0}" y="{1}" text-anchor="middle" fill="#555">{tick}</text>"##, x(tick), top + plot_height + 14.0);
        tick += step;
    }

    // Подписи и разделители строк.
    for (index, &(group, resource)) in rows.iter().enumerate() {
        let y = top + index as f64 * ROW_HEIGHT;
        let _ = writeln!(svg, r##"<line x1="{LEFT}" y1="{y}" x2="{0}" y2="{y}" stroke="{1}"/>"##, LEFT + PLOT_WIDTH, if resource == 0 { "#999" } else { "#ddd" });
        let _ = writeln!(svg, r##"<text x="{0}" y="{1}" text-anchor="end" fill="#333">группа {group} · {resource}</text>"##, LEFT - 8.0, y + ROW_HEIGHT / 2.0 + 4.0);
    }
    let _ = writeln!(svg, r##"<line x1="{LEFT}" y1="{0}" x2="{1}" y2="{0}" stroke="#999"/>"##, top + plot_height, LEFT + PLOT_WIDTH);

    // Операции.
    for op in &schedule.operations {
        let (Some(span), Some(resource)) = (op.scheduled_span, op.assigned_resource_id) else { continue };
        if span.duration() == 0 {
            continue; // операция нулевой длины ресурс не занимает
        }
        let Some(row) = row_index(op.assigned_resource_group_id, resource) else { continue };
        let batch = &schedule.batches[op.assigned_batch_id];
        let late = span.end > batch.due_time;
        let (bx, by) = (x(span.start), top + row as f64 * ROW_HEIGHT + BAR_PADDING);
        let (bw, bh) = (f64::from(span.duration()) * scale, ROW_HEIGHT - 2.0 * BAR_PADDING);
        let (stroke, stroke_width) = if late { ("#d00000", 1.6) } else { ("#666", 0.5) };
        let _ = writeln!(svg, r#"<g><title>операция {}: [{}, {}), длительность {}, партия {}, срок {}{}</title><rect x="{bx}" y="{by}" width="{bw}" height="{bh}" fill="{}" stroke="{stroke}" stroke-width="{stroke_width}"/>"#, op.id, span.start, span.end, span.duration(), op.assigned_batch_id, batch.due_time, if late { ", опаздывает" } else { "" }, batch_color(op.assigned_batch_id, batch_count));
        let label = op.id.to_string();
        if bw >= label.len() as f64 * DIGIT_WIDTH + LABEL_MARGIN {
            let _ = writeln!(svg, r##"<text x="{0}" y="{1}" text-anchor="middle" fill="#222">{2}</text>"##, bx + bw / 2.0, by + bh / 2.0 + 4.0, label);
        }
        let _ = writeln!(svg, "</g>");
    }

    // Сроки партий.
    for batch in &schedule.batches {
        let color = batch_line_color(batch.id, batch_count);
        let dx = x(batch.due_time);
        let _ = writeln!(svg, r#"<line x1="{dx}" y1="{0}" x2="{dx}" y2="{1}" stroke="{color}" stroke-width="1.5" stroke-dasharray="5 3"/>"#, top - 8.0, top + plot_height);
        let _ = writeln!(svg, r#"<text x="{dx}" y="{0}" text-anchor="middle" fill="{color}">d{1}</text>"#, top - 12.0, batch.id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::job::{Batch, Operation};
    use crate::priority::SortStrategy;
    use crate::schedulers::SerialScheduler;
    use crate::worker::ResourceGroup;

    #[test]
    fn svg_contains_every_operation_and_marks_late_ones() {
        let mut schedule = Schedule::new();
        schedule.add_resource_group(ResourceGroup::new(0, 1));
        schedule.add_batch(Batch::new(0, 0, 3, 0)); // срок 3: вторая операция опоздает
        schedule.add_operation(Operation::new(0, 2, 0, 0));
        schedule.add_operation(Operation::new(1, 2, 0, 0));
        schedule.compute(&SerialScheduler, SortStrategy::PriorityThenDueTime).unwrap();

        let svg = schedule.render_svg("тест <&>");
        assert!(svg.starts_with("<svg") && svg.trim_end().ends_with("</svg>"));
        assert!(svg.contains("операция 0:") && svg.contains("операция 1:"));
        assert_eq!(svg.matches("опаздывает").count(), 1);
        assert!(svg.contains("тест &lt;&amp;&gt;"), "title must be escaped");
    }

    #[test]
    fn comparison_draws_both_schedules_on_one_scale() {
        // Две машины, A и B по 4 и цепочка C → D: до улучшения 12, после 8.
        let mut before = Schedule::new();
        before.add_resource_group(ResourceGroup::new(0, 2));
        before.add_batch(Batch::new(0, 0, 8, 0));
        for id in 0..4 {
            before.add_operation(Operation::new(id, 4, 0, 0));
        }
        before.add_precedence(2, 3);
        before.compute(&SerialScheduler, SortStrategy::ShortestDurationFirst).unwrap();
        let mut after = before.clone();
        assert!(after.improve(&SerialScheduler, 10).unwrap() > 0);
        let backward = before.right_justified(&SerialScheduler).unwrap();

        let svg = before.render_comparison_svg(&backward, &after, "сравнение");

        assert!(svg.contains("До улучшения: длительность 12") && svg.contains("После улучшения: длительность 8"));
        assert!(svg.contains("длительность 12 → 8 (-4)"));
        assert_eq!(svg.matches("<title>операция 0:").count(), 3, "every operation is drawn in all three panels");
        assert!(svg.contains("Обратное расписание"));
        assert!(svg.contains("опоздание 4 → 0"), "legend shows tardiness before → after");
        // Шкала общая: подписи времени идут до 12 в обеих диаграммах.
        assert_eq!(svg.matches(">12</text>").count(), 3);
    }

    #[test]
    fn tick_step_keeps_the_axis_readable() {
        for horizon in [1, 7, 30, 120, 999, 5000] {
            assert!(horizon / tick_step(horizon) <= 25);
        }
    }
}
