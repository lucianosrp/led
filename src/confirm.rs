use std::io::{self, Write};

pub fn confirm(summary: &str, skip: bool) -> bool {
    if skip {
        println!("{}", summary);
        return true;
    }

    println!("{}", summary);
    print!("\nConfirm? [y/N] ");
    io::stdout().flush().ok();

    let mut input = String::new();
    if io::stdin().read_line(&mut input).is_err() {
        return false;
    }

    input.trim().eq_ignore_ascii_case("y")
}
