use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use crate::jobs::{Conversion, Failure};

#[derive(Default)]
pub(crate) struct Summary {
    pub converted: usize,
    pub skipped: usize,
    pub errors: usize,
    pub source_bytes: u64,
    pub output_bytes: u64,
    pub elapsed: Duration,
    output_folder: Option<PathBuf>,
}

impl Summary {
    pub fn record(&mut self, result: &Result<Option<Conversion>, Failure>) {
        match result {
            Ok(Some(output)) => {
                let folder = std::path::absolute(&output.path)
                    .ok()
                    .and_then(|path| path.parent().map(Path::to_path_buf));
                if self.converted == 0 {
                    self.output_folder = folder;
                } else if let (Some(common), Some(next)) = (&mut self.output_folder, folder) {
                    while !next.starts_with(&common) && common.pop() {}
                    if common.parent().is_none() {
                        self.output_folder = None;
                    }
                } else {
                    self.output_folder = None;
                }
                self.converted += 1;
                self.source_bytes += output.source_bytes as u64;
                self.output_bytes += output.bytes as u64;
            }
            Ok(None) => self.skipped += 1,
            Err(_) => self.errors += 1,
        }
    }

    pub fn attempted(&self) -> usize {
        self.converted + self.skipped + self.errors
    }

    pub fn folder(&self) -> Option<&Path> {
        self.output_folder.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn common_destination_survives_mirrored_subfolders() {
        let mut summary = Summary::default();
        for name in ["/output/one/a.jxl", "/output/two/b.jxl"] {
            summary.record(&Ok(Some(Conversion {
                path: name.into(),
                source_bytes: 5,
                bytes: 4,
                can_compare: true,
            })));
        }
        assert_eq!(summary.folder(), Some(Path::new("/output")));
    }
}
