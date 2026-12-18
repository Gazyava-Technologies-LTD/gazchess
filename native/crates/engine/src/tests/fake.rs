//! Test-only executable, compiled in the test output directory, never shipped.
use std::{
    io::{self, BufRead},
    thread::sleep,
    time::Duration,
};

fn main() {
    let path = std::env::current_exe().unwrap();
    let mode = path.file_stem().unwrap().to_str().unwrap();
    #[cfg(windows)]
    if mode == "early-helper" {
        if std::env::args_os().nth(1).is_some() {
            sleep(Duration::from_secs(60));
            return;
        }
        let helper = std::process::Command::new(&path)
            .arg("helper")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        std::fs::write("helper-pid", helper.id().to_string()).unwrap();
    }
    std::fs::write("pid", std::process::id().to_string()).unwrap();
    let mut typed = false;
    let mut multipv = 1;
    let mut weights = false;
    let mut depth = false;
    let mut second = false;
    let mut limit = false;
    let mut rating = false;
    let mut stale = false;
    for line in io::stdin().lock().lines().map_while(Result::ok) {
        match line.as_str() {
            "uci" => {
                println!("id name Local Test 1.0");
                println!("option name Threads type spin default 2 min 2 max 4");
                println!("option name MultiPV type spin default 1 min 1 max 2");
                println!("option name Huge type spin default 4 min 1 max 8589934592");
                println!(
                    "option name Style type combo default Normal var Normal var Very Aggressive"
                );
                println!("option name WeightsFile type string default <empty>");
                if mode == "rating" {
                    println!("option name UCI_LimitStrength type check default false");
                    println!("option name UCI_Elo type spin default 1700 min 1200 max 2300");
                }
                println!("uciok");
            }
            "isready" if mode == "ready-crash" || (mode == "late-duplicate-restart" && stale) => {
                return;
            }
            "isready" => {
                if stale {
                    println!("bestmove e2e4");
                    stale = false;
                }
                println!("readyok");
            }
            "ucinewgame" => (),
            "setoption name Threads value 4" => typed = true,
            "setoption name Threads value 2" => (),
            "setoption name MultiPV value 2" => multipv = 2,
            "setoption name MultiPV value 1" => (),
            "setoption name UCI_LimitStrength value true" if mode == "rating" => limit = true,
            "setoption name UCI_Elo value 1200" if mode == "rating" && limit => rating = true,
            s if s.starts_with("setoption name WeightsFile value ") => {
                weights = s.ends_with("local weights.pb.gz")
            }
            s if s.starts_with("position fen ") => {
                second = s.contains(" b KQkq") || s.ends_with(" 1 2");
            }
            s if s.starts_with("go ") => {
                if mode == "rating" && !rating {
                    return;
                }
                if mode == "crash" {
                    return;
                }
                if mode == "hang" {
                    std::fs::write("search-started", []).unwrap();
                    sleep(Duration::from_secs(30));
                }
                if mode == "illegal" {
                    println!("bestmove a1h8");
                    continue;
                }
                if mode == "late" && !second {
                    println!("info depth 10 pv e2e4");
                    sleep(Duration::from_millis(300));
                }
                if matches!(mode, "late-duplicate" | "late-duplicate-restart") {
                    if second {
                        if stale {
                            println!("bestmove e2e4");
                        }
                        println!("info depth 9 score cp 20 pv d2d4 d7d5");
                        println!("bestmove d2d4");
                    } else {
                        println!("info depth 8 score cp 10 pv e2e4 e7e5");
                        println!("bestmove e2e4");
                        stale = true;
                    }
                    continue;
                }
                if second {
                    println!("bestmove d8h4");
                    continue;
                }
                if mode == "configured" {
                    depth = s == "go depth 8";
                    if !(typed && weights && depth && multipv == 2) {
                        return;
                    }
                    println!("info multipv 2 depth 8 score cp -31 pv d2d4 d7d5");
                }
                if mode == "bare" {
                    println!("bestmove e2e4");
                    continue;
                }
                if !depth && s != "go movetime 75" {
                    return;
                }
                println!("info score cp 36 depth 8 pv e2e4 c7c5");
                println!("bestmove e2e4");
                if mode == "idle-exit" {
                    return;
                }
            }
            _ => return, // e.g. writing Hash or WDL without checking support
        }
    }
}
