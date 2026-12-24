//! Kommandozeile als eigenes Programm. Windows braucht es, weil Fensterprogramme dort nichts in die Konsole schreiben.

fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    std::process::exit(pixelflop::cli::run(&args).unwrap_or_else(|| {
        eprintln!("{}", pixelflop::cli::help());
        2
    }));
}
