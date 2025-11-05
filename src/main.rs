use anyhow::{anyhow, Context, Result};
use chrono::{DateTime, Utc};
use clap::{Parser, Subcommand};
use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf};
use std::io::{self, Write};
use rodio::{Decoder, OutputStream, Sink};
use std::io::BufReader;

#[derive(Parser)]
#[command(name = "study_tap", version, about = "A CLI tool to track study sessions")]
struct Cli {
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Start a new study session
    Start,
    /// Mark that you opened your phone
    Open,
    /// Mark that you closed your phone
    Close,
    /// End the current session, print stats, and save to history
    End {
        #[arg(short, long)]
        note: Option<String>,
    },
    /// Show cumulative stats (optionally last N days)
    Stats {
        /// Show stats for the last N days
        #[arg(long)]
        days: Option<u32>,
    },
}

#[derive(Debug, Serialize, Deserialize, Clone)]
struct OpenEvent {
    start: DateTime<Utc>,
    end: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
struct Session {
    started_at: DateTime<Utc>,
    active_open: Option<DateTime<Utc>>,
    opens: Vec<OpenEvent>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
struct SessionSummary {
    started_at: DateTime<Utc>,
    ended_at: DateTime<Utc>,
    duration_secs: i64,
    phone_time_secs: i64,
    pickups: usize,
    avg_pickup_secs: f64,
    longest_phone_free_secs: i64,
    phone_pct: f64,
    note: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Default)]
struct History {
    sessions: Vec<SessionSummary>,
}

#[derive(Debug, Serialize, Deserialize, Default)]
struct AppConfig {
    sound_enabled: bool,
    open_sound: Option<String>,
    close_sound: Option<String>,
}

fn config_path() -> Result<PathBuf> {
    Ok(data_dir()?.join("config.json"))
}


fn load_config() -> AppConfig {
    let p = match config_path() {
        Ok(p) => p,
        Err(_) => return AppConfig::default(),
    };
    if !p.exists() {
        return AppConfig::default();
    }
    match fs::read_to_string(&p) {
        Ok(s) => serde_json::from_str(&s).unwrap_or_default(),
        Err(_) => AppConfig::default(),
    }
}

fn play_sound_file(path: &str) -> Result<()> {
    // Fail fast with helpful messages
    fs::metadata(path)
        .with_context(|| format!("sound file not found: {}", path))?;

    // Get default output device
    let (_stream, handle) = OutputStream::try_default()
        .context("no default audio output device (check Windows Sound settings / not WSL)")?;

    // Create a sink (output stream)
    let sink = Sink::try_new(&handle).context("failed to create audio sink")?;

    // Open & decode
    let file = std::fs::File::open(path)
        .with_context(|| format!("failed to open sound file: {}", path))?;
    let source = Decoder::new(BufReader::new(file))
        .context("failed to decode audio (use a short WAV to be safe)")?;

    // Play & block until end so stream isn't dropped early
    sink.append(source);
    sink.sleep_until_end();
    Ok(())
}

fn play_open_sound() {
    let cfg = load_config();
    if cfg.sound_enabled {
        if let Some(path) = cfg.open_sound.as_deref() {
            if let Err(e) = play_sound_file(path) {
                eprintln!("open sound error: {e:?}");
            } else {
                return;
            }
        }
    }
    // fallback beep if no sound
    print!("\x07");
    let _ = io::stdout().flush();
}

fn play_close_sound() {
    let cfg = load_config();
    if cfg.sound_enabled {
        if let Some(path) = cfg.close_sound.as_deref() {
            if let Err(e) = play_sound_file(path) {
                eprintln!("close sound error: {e:?}");
            } else {
                return;
            }
        }
    }
    // fallback beep if no sound
    print!("\x07");
    let _ = io::stdout().flush();
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Cmd::Start => cmd_start(),
        Cmd::Open => cmd_open(),
        Cmd::Close => cmd_close(),
        Cmd::End { note } => cmd_end(note),
        Cmd::Stats { days } => cmd_stats(days),
    }
}


fn data_dir() -> Result<PathBuf> {
    let proj = ProjectDirs::from("dev", "liamg", "study_tap")
        .ok_or_else(|| anyhow!("could not resolve data dir"))?;
    let dir = proj.data_dir().to_path_buf();
    fs::create_dir_all(&dir).ok();
    Ok(dir)
}

fn session_path() -> Result<PathBuf> {
    Ok(data_dir()?.join("session.json"))
}

fn history_path() -> Result<PathBuf> {
    Ok(data_dir()?.join("history.json"))
}

fn load_session() -> Result<Session> {
    let p = session_path()?;
    let s = fs::read_to_string(&p)
        .with_context(|| format!("no active session found at {}", p.display()))?;
    Ok(serde_json::from_str(&s)?)
}

fn save_session(sess: &Session) -> Result<()> {
    let p = session_path()?;
    let s = serde_json::to_string_pretty(sess)?;
    fs::write(p, s)?;
    Ok(())
}

fn clear_session() -> Result<()> {
    let p = session_path()?;
    if p.exists() {
        fs::remove_file(p)?;
    }
    Ok(())
}

fn load_history() -> Result<History> {
    let p = history_path()?;
    if !p.exists() {
        return Ok(History::default());
    }
    let s = fs::read_to_string(&p)?;
    Ok(serde_json::from_str(&s)?)
}

fn save_history(h: &History) -> Result<()> {
    let p = history_path()?;
    let s = serde_json::to_string_pretty(h)?;
    fs::write(p, s)?;
    Ok(())
}

fn cmd_start() -> Result<()> {
    if session_path()?.exists() {
        return Err(anyhow!("there's already an active session. run `study_tap end` first."));
    }
    let sess = Session {
        started_at: Utc::now(),
        active_open: None,
        opens: vec![],
    };
    save_session(&sess)?;
    println!("📚 Started session at {}", sess.started_at);
    Ok(())
}

fn cmd_open() -> Result<()> {
    play_open_sound();
    let mut sess = load_session()?;
    if sess.active_open.is_some() {
        println!("(already marked as open — ignoring)");
        return Ok(());
    }
    sess.active_open = Some(Utc::now());
    save_session(&sess)?;
    println!("📱 Phone OPEN at {}", sess.active_open.unwrap());
    Ok(())
}

fn cmd_close() -> Result<()> {
    play_close_sound();
    let mut sess = load_session()?;
    match sess.active_open {
        None => {
            println!("(no active open — ignoring)");
        }
        Some(start) => {
            let end = Utc::now();
            if end > start {
                sess.opens.push(OpenEvent { start, end });
            }
            sess.active_open = None;
            save_session(&sess)?;
            let dur = (end - start).num_seconds().max(0);
            println!("🔒 Phone CLOSE at {} ({}s)", end, dur);
        }
    }
    Ok(())
}

fn cmd_end(note: Option<String>) -> Result<()> {
    let mut sess = load_session()?;

    // if session is ended while phone is still open, close it now
    if let Some(start) = sess.active_open.take() {
        let end = Utc::now();
        if end > start {
            sess.opens.push(OpenEvent { start, end });
        }
    }

    let ended_at = Utc::now();
    let duration_secs = (ended_at - sess.started_at).num_seconds().max(0);

    let phone_time_secs: i64 = sess
        .opens
        .iter()
        .map(|e| (e.end - e.start).num_seconds().max(0))
        .sum();

    let pickups = sess.opens.len();
    let avg_pickup_secs = if pickups > 0 {
        phone_time_secs as f64 / pickups as f64
    } else {
        0.0
    };

    // longest phone-free streak
    let longest_phone_free_secs = if sess.opens.is_empty() {
        duration_secs
    } else {
        let mut evts = sess.opens.clone();
        evts.sort_by_key(|e| e.start);

        let mut gaps: Vec<i64> = Vec::new();
        // pre-gap
        gaps.push((evts[0].start - sess.started_at).num_seconds().max(0));
        // middle gaps
        for w in evts.windows(2) {
            gaps.push((w[1].start - w[0].end).num_seconds().max(0));
        }
        // post-gap
        gaps.push((ended_at - evts.last().unwrap().end).num_seconds().max(0));

        gaps.into_iter().max().unwrap_or(0)
    };

    let phone_pct = if duration_secs > 0 {
        100.0 * (phone_time_secs as f64) / (duration_secs as f64)
    } else {
        0.0
    };

    let summary = SessionSummary {
        started_at: sess.started_at,
        ended_at,
        duration_secs,
        phone_time_secs,
        pickups,
        avg_pickup_secs,
        longest_phone_free_secs,
        phone_pct,
        note,
    };

    // save to history
    let mut history = load_history()?;
    history.sessions.push(summary.clone());
    save_history(&history)?;

    // print report
    println!("\n===== 📊 SESSION STATS =====");
    println!("Start:           {}", summary.started_at);
    println!("End:             {}", summary.ended_at);
    println!(
        "Duration:        {} min {} s",
        summary.duration_secs / 60,
        summary.duration_secs % 60
    );
    println!(
        "Phone time:      {} min {} s (≈{:.1}%)",
        summary.phone_time_secs / 60,
        summary.phone_time_secs % 60,
        summary.phone_pct
    );
    println!("Pickups:         {}", summary.pickups);
    println!("Avg pickup:      {:.1} s", summary.avg_pickup_secs);
    println!(
        "Longest no-phone streak: {} min {} s",
        summary.longest_phone_free_secs / 60,
        summary.longest_phone_free_secs % 60
    );
    if let Some(n) = &summary.note {
        println!("Note:             {}", n);
    }
    println!("============================\n");

    clear_session()?;
    Ok(())
}

fn cmd_stats(days: Option<u32>) -> Result<()> {
    let hist = load_history()?;
    if hist.sessions.is_empty() {
        println!("No sessions logged yet.");
        return Ok(());
    }

    let cutoff = days.map(|d| Utc::now() - chrono::Duration::days(d as i64));

    let filtered: Vec<&SessionSummary> = hist
        .sessions
        .iter()
        .filter(|s| match cutoff {
            None => true,
            Some(c) => s.ended_at >= c, // filter by when session ended
        })
        .collect();

    if filtered.is_empty() {
        println!("No sessions found in the specified time range.");
        return Ok(());
    }

    let tot_sessions = filtered.len();
    let tot_duration: i64 = filtered.iter().map(|s| s.duration_secs).sum();
    let tot_phone_secs: i64 = filtered.iter().map(|s| s.phone_time_secs).sum();
    let tot_pickups: usize = filtered.iter().map(|s| s.pickups).sum();
    let avg_phone_pct = {
        let sum_pct: f64 = filtered.iter().map(|s| s.phone_pct).sum();
        sum_pct / (tot_sessions as f64)
    };
    let best_streak = filtered
        .iter()
        .map(|s| s.longest_phone_free_secs)
        .max()
        .unwrap_or(0);

    println!(
        "===== 📈 CUMULATIVE STATS {}=====",
        days.map(|d| format!("(last {} days) ", d))
            .unwrap_or_default()
    );
    println!("Sessions:        {}", tot_sessions);
    println!(
        "Total study:     {} h {} min",
        tot_duration / 3600,
        (tot_duration % 3600) / 60
    );
    println!("Total phone:     {} min", tot_phone_secs / 60);
    println!("Total pickups:   {}", tot_pickups);
    println!("Avg phone %:     {:.1}%", avg_phone_pct);
    println!(
        "Best no-phone streak: {} min {} s",
        best_streak / 60,
        best_streak % 60
    );

        // Show recent notes (most recent first), up to 10
    let mut noted: Vec<_> = filtered
        .iter()
        .filter_map(|s| s.note.as_ref().map(|n| (s.ended_at, n)))
        .collect();

    if !noted.is_empty() {
        // newest first
        noted.sort_by_key(|(t, _)| *t);
        noted.reverse();

        println!("\nRecent notes:");
        for (i, (t, n)) in noted.into_iter().take(10).enumerate() {
            println!("  {:>2}. [{}] {}", i + 1, t.format("%Y-%m-%d %H:%M"), n);
        }
    }
    println!("===============================");

    Ok(())
}
