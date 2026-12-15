use rcpsp::instance::{load_instance_from_json, save_instance_to_json};
use rcpsp::leaderboard::{run_leaderboard, run_leaderboard_for_instance};
use rcpsp::schedule_generator::{GenerationConfig, generate_schedule, load_config_from_json};
use std::env;
use std::path::PathBuf;

const USAGE: &str = "usage:
  rcpsp [config.json]                    leaderboard on random tasks generated from the config
  rcpsp --instance task.json             leaderboard on the task from the file
  rcpsp [config.json] --export task.json write the task generated for the config's random_seed to a file";

fn fail(message: impl std::fmt::Display) -> ! {
    eprintln!("{message}");
    std::process::exit(1);
}

fn main() {
    let mut config_path: Option<PathBuf> = None;
    let mut instance_path: Option<PathBuf> = None;
    let mut export_path: Option<PathBuf> = None;

    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--instance" => instance_path = Some(args.next().map(PathBuf::from).unwrap_or_else(|| fail(USAGE))),
            "--export" => export_path = Some(args.next().map(PathBuf::from).unwrap_or_else(|| fail(USAGE))),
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
        run_leaderboard_for_instance(&schedule);
        return;
    }

    let config: GenerationConfig = match config_path {
        Some(path) => load_config_from_json(&path).unwrap_or_else(|e| fail(format!("Error while loading config {}: {}", path.display(), e))),
        None => GenerationConfig::default(),
    };

    if let Some(path) = export_path {
        let mut schedule = generate_schedule(&config);
        schedule.random_seed = config.random_seed;
        save_instance_to_json(&schedule, &path).unwrap_or_else(|e| fail(format!("Error while saving task {}: {e}", path.display())));
        println!("Task saved to {}", path.display());
        return;
    }

    run_leaderboard(&config);
}
