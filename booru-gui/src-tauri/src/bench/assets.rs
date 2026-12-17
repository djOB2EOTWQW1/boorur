use super::images::{Preview, samples};
use std::io;
use tempfile::TempDir;

pub struct Store(pub TempDir);

impl Store {
    pub fn new() -> io::Result<Self> {
        let mut builder = tempfile::Builder::new();
        builder.prefix("boorur-bench-");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(std::fs::Permissions::from_mode(0o700));
        }
        Ok(Self(builder.tempdir()?))
    }

    pub fn prepare(&mut self) -> io::Result<Vec<Preview>> {
        samples()
            .enumerate()
            .map(|(i, (bytes, format, width))| {
                let path = self.0.path().join(format!("{i}.{format}"));
                std::fs::write(&path, bytes)?;
                Ok(Preview {
                    source: path
                        .into_os_string()
                        .into_string()
                        .map_err(|_| io::ErrorKind::InvalidData)?,
                    width,
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn private_and_temporary() {
        let mut store = Store::new().unwrap();
        let path = store.0.path().to_owned();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(path.metadata().unwrap().permissions().mode() & 0o077, 0);
        }
        for (preview, (bytes, _, _)) in store.prepare().unwrap().iter().zip(samples()) {
            assert_eq!(std::fs::read(&preview.source).unwrap(), bytes);
        }
        drop(store);
        assert!(!path.exists());
    }
}
