use std::collections::BTreeSet;
use std::io::{self, BufRead, IsTerminal, Write};

pub fn pick_numbers(count: usize) -> io::Result<Vec<usize>> {
    loop {
        print!("Select tools to install (e.g. 1, 1 3, 2-4, all; Enter to cancel): ");
        io::stdout().flush()?;
        let mut line = String::new();
        if io::stdin().lock().read_line(&mut line)? == 0 {
            println!();
            return Ok(Vec::new());
        }
        match parse_selection(&line, count) {
            Ok(indices) => return Ok(indices),
            Err(message) => eprintln!("error: {message}"),
        }
    }
}

pub fn confirm(question: &str) -> bool {
    let stdin = io::stdin();
    if !stdin.is_terminal() {
        eprintln!("{question} [y/N] n (no interactive terminal, answering no)");
        return false;
    }
    eprint!("{question} [y/N] ");
    let _ = io::stderr().flush();
    let mut line = String::new();
    if stdin.lock().read_line(&mut line).is_err() {
        eprintln!();
        return false;
    }
    matches!(line.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}

fn parse_selection(input: &str, count: usize) -> Result<Vec<usize>, String> {
    let input = input.trim();
    if input.is_empty() {
        return Ok(Vec::new());
    }
    if input.eq_ignore_ascii_case("all") {
        return Ok((0..count).collect());
    }
    let mut selected = BTreeSet::new();
    for token in input
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|t| !t.is_empty())
    {
        let (start, end) = match token.split_once('-') {
            Some((start, end)) => (parse_number(start, count)?, parse_number(end, count)?),
            None => {
                let number = parse_number(token, count)?;
                (number, number)
            }
        };
        if start > end {
            return Err(format!("invalid range {token:?}"));
        }
        selected.extend(start - 1..end);
    }
    Ok(selected.into_iter().collect())
}

fn parse_number(text: &str, count: usize) -> Result<usize, String> {
    match text.trim().parse::<usize>() {
        Ok(number) if (1..=count).contains(&number) => Ok(number),
        _ => Err(format!("{text:?} is not a number between 1 and {count}")),
    }
}
