use std::io::{self, Write};

pub struct ProgressLine {
    label: String,
    last_percent: Option<u64>,
    visible: bool,
}

impl ProgressLine {
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            last_percent: None,
            visible: false,
        }
    }

    pub fn update(&mut self, downloaded: u64, total: Option<u64>) {
        let Some(percent) = percent(downloaded, total) else {
            return;
        };
        if self.last_percent == Some(percent) {
            return;
        }
        self.last_percent = Some(percent);
        self.visible = true;
        eprint!("\r{} {percent:>3}%", self.label);
        let _ = io::stderr().flush();
    }

    pub fn finish(&mut self) {
        if std::mem::take(&mut self.visible) {
            eprintln!();
        }
        self.last_percent = None;
    }
}

impl Drop for ProgressLine {
    fn drop(&mut self) {
        self.finish();
    }
}

#[derive(Default)]
pub struct MultiProgress {
    current: Option<(String, ProgressLine)>,
}

impl MultiProgress {
    pub fn update(&mut self, item: &str, downloaded: u64, total: Option<u64>) {
        if self.current.as_ref().map(|(name, _)| name.as_str()) != Some(item) {
            self.current = Some((
                item.to_owned(),
                ProgressLine::new(format!("Updating {item}...")),
            ));
        }
        if let Some((_, line)) = &mut self.current {
            line.update(downloaded, total);
        }
    }
}

fn percent(downloaded: u64, total: Option<u64>) -> Option<u64> {
    let total = total.filter(|&total| total > 0)?;
    Some(downloaded.min(total).saturating_mul(100) / total)
}
