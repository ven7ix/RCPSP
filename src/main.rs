use rcpsp::instance::{load_instance_from_json, save_instance_to_json};
use rcpsp::leaderboard::{run_leaderboard, run_leaderboard_for_instance};
use rcpsp::output::{DEFAULT_OUTPUT_DIR, RunOutput};
use rcpsp::improvement::ImproveConfig;
use rcpsp::study::run_improvement_study;
use rcpsp::schedule_generator::{GenerationConfig, generate_schedule, load_config_from_json};
use std::env;
use std::path::{Path, PathBuf};

const USAGE: &str = "usage:
  rcpsp [config.json] [options]             leaderboard on random tasks generated from the config
  rcpsp --instance task.json [options]      leaderboard on the task from the file
  rcpsp [config.json] --export task.json    write the task generated for the config's random_seed to a file

options:
  --out DIR     base folder for results (default: output)
  --study       instead of the leaderboard, compare schedules without and with improvement
  --problem     also describe the task conditions in problem/conditions.html

results go to <out>/<task name>/solution (leaderboards, schedule images)
and <out>/<task name>/problem (task.json, dependency_graph.svg, conditions.html)";

fn fail(message: impl std::fmt::Display) -> ! {
    eprintln!("{message}");
    std::process::exit(1);
}

fn file_stem(path: &Path) -> String {
    path.file_stem()
        .map_or_else(|| "task".to_string(), |stem| stem.to_string_lossy().into_owned())
}

fn main() {
    let mut config_path: Option<PathBuf> = None;
    let mut instance_path: Option<PathBuf> = None;
    let mut export_path: Option<PathBuf> = None;
    let mut out_dir = PathBuf::from(DEFAULT_OUTPUT_DIR);
    let mut describe_conditions = false;
    let mut study = false;

    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || args.next().map(PathBuf::from).unwrap_or_else(|| fail(USAGE));
        match arg.as_str() {
            "--instance" => instance_path = Some(value()),
            "--export" => export_path = Some(value()),
            "--out" => out_dir = value(),
            "--problem" => describe_conditions = true,
            "--study" => study = true,
            "--help" | "-h" => fail(USAGE),
            _ if config_path.is_none() => config_path = Some(PathBuf::from(arg)),
            _ => fail(USAGE),
        }
    }

    if let Some(path) = instance_path {
        if config_path.is_some() || export_path.is_some() {
            fail(USAGE);
        }
        let schedule = load_instance_from_json(&path).unwrap_or_else(|e| fail(format!("Error while loading task {}: {e}", path.display())));
        let description = format!("task from file {}", path.display());
        let out = RunOutput::new(&out_dir, &file_stem(&path), description, describe_conditions).unwrap_or_else(|e| fail(format!("Error while creating output folder in {}: {e}", out_dir.display())));
        run_leaderboard_for_instance(&schedule, &out);
        println!("Results saved to {}", out.solution_dir.parent().unwrap_or(&out_dir).display());
        return;
    }

    let config: GenerationConfig = match &config_path {
        Some(path) => load_config_from_json(path).unwrap_or_else(|e| fail(format!("Error while loading config {}: {}", path.display(), e))),
        None => GenerationConfig::default(),
    };

    if let Some(path) = export_path {
        let mut schedule = generate_schedule(&config);
        schedule.random_seed = config.random_seed;
        save_instance_to_json(&schedule, &path).unwrap_or_else(|e| fail(format!("Error while saving task {}: {e}", path.display())));
        println!("Task saved to {}", path.display());
        return;
    }

    let config_name = config_path
        .as_deref()
        .map_or_else(|| "default".to_string(), file_stem);
    let (first, last) = (config.random_seed, config.random_seed + config.seed_count.saturating_sub(1));
    let task_name = format!("{config_name}_seeds_{first}-{last}");
    let description = format!("random tasks generated from config {config_name}, seeds {first}..={last} ({} tasks); images and problem files show seed {first}", config.seed_count);
    let out = RunOutput::new(&out_dir, &task_name, description, describe_conditions).unwrap_or_else(|e| fail(format!("Error while creating output folder in {}: {e}", out_dir.display())));
    if study {
        run_improvement_study(&config, &ImproveConfig::default(), &out);
    } else {
        run_leaderboard(&config, &out);
    }
    println!("Results saved to {}", out.solution_dir.parent().unwrap_or(&out_dir).display());
}
