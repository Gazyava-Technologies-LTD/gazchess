//! Local UCI handshake fixture. Does not read or write any external files.
use std::io::{BufRead, stdin};

fn main() {
    let executable = std::env::current_exe().unwrap();
    for line in stdin().lock().lines().map_while(Result::ok) {
        match line.as_str() {
            "uci" => println!("id name Local fixture\nuciok"),
            "isready" if executable.file_stem().unwrap() != "fail" => println!("readyok"),
            _ => break,
        }
    }
}
