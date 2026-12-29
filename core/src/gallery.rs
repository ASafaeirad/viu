use std::borrow::Cow;
use std::fs;
use std::path::{self, Path, PathBuf};

pub const EXTENSIONS: &[&str] = &[
    "jpg", "jpeg", "jfif", "jpe", "png", "apng", "gif", "webp", "avif", "heif", "heic", "jxl",
    "svg", "svgz", "bmp", "ico", "tiff", "tif", "tga", "qoi", "dds", "hdr", "exr", "pbm", "pgm",
    "ppm", "pnm", "pam", "ff",
];

pub(crate) fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

fn filename(path: &Path) -> Cow<'_, str> {
    path.file_name().unwrap_or_default().to_string_lossy()
}

pub struct Gallery {
    files: Vec<(usize, PathBuf)>,
    index: usize,
}

impl Gallery {
    pub fn open(path: &Path) -> std::io::Result<Self> {
        let path = path::absolute(path)?;
        let selected = fs::metadata(&path)?.is_file();
        let dir = if selected {
            path.parent().unwrap()
        } else {
            &path
        };

        let mut files = Vec::new();
        match fs::read_dir(dir) {
            Ok(entries) => {
                for entry in entries.flatten() {
                    let file = entry.path();
                    if file != path
                        && EXTENSIONS.contains(&extension(&file).as_str())
                        && file.is_file()
                    {
                        files.push(file);
                    }
                }
            }
            // A readable file can live in a directory we cannot list.
            Err(_) if selected => {}
            Err(error) => return Err(error),
        }
        if selected {
            files.push(path.clone());
        }
        if files.is_empty() {
            return Err(std::io::Error::other("no supported images in this folder"));
        }

        files.sort_by(|a, b| {
            natord::compare_ignore_case(&filename(a), &filename(b)).then_with(|| a.cmp(b))
        });
        let index = files.iter().position(|file| file == &path).unwrap_or(0);
        Ok(Self {
            files: files.into_iter().enumerate().collect(),
            index,
        })
    }

    pub fn current(&self) -> &Path {
        self.path(self.index)
    }

    pub fn path(&self, index: usize) -> &Path {
        &self.files[index].1
    }

    /// Stable thumbnail key even when earlier files are removed.
    pub fn id(&self, index: usize) -> usize {
        self.files[index].0
    }

    /// Keep a valid selection until the window closes on the final file.
    pub fn delete_current(&mut self) -> std::io::Result<bool> {
        fs::remove_file(self.current())?;
        if self.len() == 1 {
            return Ok(false);
        }
        self.files.remove(self.index);
        self.select(self.index);
        Ok(true)
    }

    pub fn filename(&self) -> Cow<'_, str> {
        filename(self.current())
    }

    pub fn name(&self, index: usize) -> Cow<'_, str> {
        filename(self.path(index))
    }

    pub fn index(&self) -> usize {
        self.index
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn select(&mut self, index: usize) {
        self.index = index.min(self.files.len() - 1);
    }

    /// The index `direction` images away, wrapping at both ends.
    pub fn neighbor(&self, direction: isize) -> usize {
        (self.index as isize + direction).rem_euclid(self.files.len() as isize) as usize
    }
}
