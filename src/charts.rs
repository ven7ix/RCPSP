//! Столбчатые диаграммы для лидербордов в формате SVG (без внешних зависимостей).
//!
//! Горизонтальные столбцы: строка — стратегия, в строке по одному столбцу на серию (например,
//! Serial и Parallel). Легенда сверху, подпись оси значений снизу, подпись оси категорий слева.
//! Если значения мало отличаются друг от друга, ось значений начинается не с нуля, иначе
//! разницу не было бы видно.

use std::fmt::Write as _;
use std::path::Path;

use crate::visualization::escape;

const WIDTH: f64 = 760.0;
const LEFT: f64 = 250.0;
const RIGHT: f64 = 40.0;
const TOP: f64 = 52.0;
const BOTTOM: f64 = 62.0;
const MIN_GROUP_HEIGHT: f64 = 36.0;
/// Свободное место над и под столбцами одной группы.
const GROUP_PADDING: f64 = 8.0;
const BAR_HEIGHT: f64 = 12.0;
const BAR_GAP: f64 = 1.0;
const FONT: &str = "'Times New Roman', Times, serif";

/// Серия данных: имя в легенде, цвет и значения по строкам диаграммы.
pub struct Series {
    pub name: String,
    pub color: &'static str,
    pub values: Vec<f64>,
}

/// Описание диаграммы. `rows[i]` подписывает `i`-ю группу столбцов.
pub struct BarChart {
    pub rows: Vec<String>,
    pub series: Vec<Series>,
    /// Подпись оси значений, например «Время (меньше – лучше)».
    pub value_label: String,
    /// Подпись оси категорий, например «Стратегия сортировки».
    pub category_label: String,
    /// Число знаков после запятой в подписях столбцов.
    pub decimals: usize,
}

pub const GREEN: &str = "#7ed957";
pub const BLUE: &str = "#4a7dff";
pub const DARK_GREEN: &str = "#2f9e2f";
pub const DARK_BLUE: &str = "#1f4fd8";

/// Красивый шаг делений (1, 2, 5 × 10ⁿ), чтобы на оси было около `target` делений.
pub(crate) fn nice_step(range: f64, target: f64) -> f64 {
    let raw = (range / target).max(f64::MIN_POSITIVE);
    let magnitude = 10f64.powf(raw.log10().floor());
    let fraction = raw / magnitude;
    let nice = if fraction <= 1.0 { 1.0 } else if fraction <= 2.0 { 2.0 } else if fraction <= 5.0 { 5.0 } else { 10.0 };
    nice * magnitude
}

/// Границы и шаг оси значений: `(начало, конец, шаг)`. Ось начинается с нуля, если разброс значений
/// велик (больше 40% максимума), иначе — чуть ниже минимума, чтобы различия были заметны.
pub(crate) fn axis_range(min: f64, max: f64) -> (f64, f64, f64) {
    // Все значения нулевые (например, ни одна партия не успела): рисуем пустую шкалу от 0 до 1.
    if max <= 0.0 {
        return (0.0, 1.0, 0.2);
    }
    let max = max.max(min).max(f64::MIN_POSITIVE);
    let spread = (max - min) / max;
    let truncated = spread <= 0.4 && min > 0.0;
    let low = if truncated { min - 0.15 * (max - min).max(max * 0.02) } else { 0.0 };
    let step = nice_step(max - low, 7.0);
    let start = if truncated { (low / step).floor() * step } else { 0.0 };
    let end = ((max + 0.08 * (max - start) - start) / step).ceil() * step + start;
    (start, end, step)
}

fn format_tick(value: f64, step: f64) -> String {
    if step >= 1.0 { format!("{value:.0}") } else { format!("{value:.1}") }
}

impl BarChart {
    pub fn render_svg(&self) -> String {
        let rows = self.rows.len();
        let values = self.series.iter().flat_map(|s| s.values.iter().copied());
        let (min, max) = values.fold((f64::INFINITY, 0.0f64), |(lo, hi), v| (lo.min(v), hi.max(v)));
        let (start, end, step) = axis_range(if min.is_finite() { min } else { 0.0 }, max);
        let plot_width = WIDTH - LEFT - RIGHT;
        let block = self.series.len() as f64 * (BAR_HEIGHT + BAR_GAP);
        let group_height = MIN_GROUP_HEIGHT.max(block + GROUP_PADDING);
        let plot_height = rows as f64 * group_height;
        let height = TOP + plot_height + BOTTOM;
        let x = |v: f64| LEFT + (v - start) / (end - start) * plot_width;

        let mut svg = String::new();
        let _ = writeln!(svg, r#"<svg xmlns="http://www.w3.org/2000/svg" width="{WIDTH}" height="{height}" viewBox="0 0 {WIDTH} {height}" font-family="{FONT}" font-size="13">"#);
        let _ = writeln!(svg, r#"<rect width="100%" height="100%" fill="white"/>"#);

        // Легенда по центру сверху: ширина элемента зависит от длины имени серии.
        let widths: Vec<f64> = self.series.iter().map(|s| s.name.chars().count() as f64 * 8.5 + 50.0).collect();
        let mut lx = (WIDTH - widths.iter().sum::<f64>()) / 2.0;
        for (series, width) in self.series.iter().zip(&widths) {
            let _ = writeln!(svg, r#"<circle cx="{0}" cy="22" r="8" fill="{1}"/><text x="{2}" y="27" font-size="15">{3}</text>"#, lx + 8.0, series.color, lx + 22.0, escape(&series.name));
            lx += width;
        }

        // Деления и подписи оси значений.
        let mut tick = start;
        while tick <= end + step * 1e-9 {
            let tx = x(tick);
            let _ = writeln!(svg, r##"<line x1="{tx}" y1="{0}" x2="{tx}" y2="{1}" stroke="#000" stroke-width="1"/>"##, TOP + plot_height, TOP + plot_height + 5.0);
            let _ = writeln!(svg, r##"<text x="{tx}" y="{0}" text-anchor="middle" font-size="14">{1}</text>"##, TOP + plot_height + 22.0, format_tick(tick, step));
            tick += step;
        }
        let _ = writeln!(svg, r##"<line x1="{LEFT}" y1="{0}" x2="{1}" y2="{0}" stroke="#000"/>"##, TOP + plot_height, LEFT + plot_width);
        let _ = writeln!(svg, r##"<line x1="{LEFT}" y1="{TOP}" x2="{LEFT}" y2="{0}" stroke="#000"/>"##, TOP + plot_height);
        let _ = writeln!(svg, r#"<text x="{0}" y="{1}" text-anchor="middle" font-size="15">{2}</text>"#, LEFT + plot_width / 2.0, height - 12.0, escape(&self.value_label));
        let _ = writeln!(svg, r#"<text transform="translate(16 {0}) rotate(-90)" text-anchor="middle" font-size="15">{1}</text>"#, TOP + plot_height / 2.0, escape(&self.category_label));

        // Столбцы.
        for (row, label) in self.rows.iter().enumerate() {
            let group_top = TOP + row as f64 * group_height;
            let _ = writeln!(svg, r#"<text x="{0}" y="{1}" text-anchor="end" font-size="14">{2}</text>"#, LEFT - 8.0, group_top + group_height / 2.0 + 4.5, escape(label));
            for (i, series) in self.series.iter().enumerate() {
                let Some(&value) = series.values.get(row) else { continue };
                let y = group_top + (group_height - block) / 2.0 + i as f64 * (BAR_HEIGHT + BAR_GAP);
                let width = (x(value) - LEFT).max(0.0);
                let _ = writeln!(svg, r#"<rect x="{LEFT}" y="{y}" width="{width}" height="{BAR_HEIGHT}" fill="{0}"><title>{1}: {2:.3$}</title></rect>"#, series.color, escape(&series.name), value, self.decimals);
                let _ = writeln!(svg, r#"<text x="{0}" y="{1}" font-size="10">{2:.3$}</text>"#, LEFT + width + 3.0, y + BAR_HEIGHT - 2.5, value, self.decimals);
            }
        }
        svg.push_str("</svg>\n");
        svg
    }

    pub fn save_svg(&self, path: impl AsRef<Path>) -> std::io::Result<()> {
        std::fs::write(path, self.render_svg())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nice_steps_are_1_2_5() {
        assert_eq!(nice_step(35.0, 7.0), 5.0);
        assert_eq!(nice_step(900.0, 7.0), 200.0);
        assert_eq!(nice_step(0.7, 7.0), 0.1);
    }

    #[test]
    fn close_values_get_a_truncated_axis_and_far_values_start_at_zero() {
        let (start, end, _) = axis_range(201.4, 236.5);
        assert!(start > 150.0 && start <= 201.4 && end >= 236.5, "{start} {end}");
        let (start, end, _) = axis_range(600.0, 1900.0);
        assert!(start == 0.0 && end >= 1900.0);
    }

    #[test]
    fn all_zero_values_get_a_unit_axis() {
        assert_eq!(axis_range(0.0, 0.0), (0.0, 1.0, 0.2));
    }

    #[test]
    fn svg_has_a_bar_and_a_label_for_every_value_and_escapes_text() {
        let chart = BarChart {
            rows: vec!["A<&>".into(), "B".into()],
            series: vec![
                Series { name: "Serial".into(), color: GREEN, values: vec![200.0, 210.0] },
                Series { name: "Parallel".into(), color: BLUE, values: vec![205.0, 220.0] },
            ],
            value_label: "Время (меньше – лучше)".into(),
            category_label: "Стратегия сортировки".into(),
            decimals: 1,
        };
        let svg = chart.render_svg();
        assert_eq!(svg.matches("<rect x=").count(), 4);
        assert!(svg.contains("A&lt;&amp;&gt;") && svg.contains("220.0") && svg.trim_end().ends_with("</svg>"));
    }
}
