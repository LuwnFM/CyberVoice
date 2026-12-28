use bzip2::read::BzDecoder;
use std::{
    fs::File,
    io::{self, BufReader, Read},
    path::{Component, Path},
};

fn extract(source: impl Read, dir: &Path, name: &str) -> io::Result<()> {
    let mut archive = tar::Archive::new(BzDecoder::new(source));
    for entry in archive.entries()? {
        let mut entry = entry?;
        let kind = entry.header().entry_type();
        let path = entry.path()?;
        if !(kind.is_dir() || kind.is_file())
            || !path.starts_with(name)
            || path
                .components()
                .any(|c| !matches!(c, Component::Normal(_)))
        {
            return Err(io::Error::other("Unexpected model archive entry"));
        }
        if !entry.unpack_in(dir)? {
            return Err(io::Error::other("Unsafe archive path"));
        }
    }
    Ok(())
}

// setup.cmd checks the SHA-256 first. Accept only the two known bundles in a
// new staging directory. Never overwrite an installed model.
pub fn unpack_model(stage: &Path, name: &str) -> io::Result<()> {
    if !matches!(name, crate::ASR | crate::TTS)
        || stage.components().count() != 1
        || !stage.to_string_lossy().starts_with(".setup-")
        || stage.symlink_metadata()?.file_type().is_symlink()
        || stage.join(name).try_exists()?
    {
        return Err(io::Error::other("Invalid model or staging directory"));
    }
    let file = File::open(stage.join(format!("{name}.tar.bz2")))?;
    extract(BufReader::new(file), stage, name)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn extracts_only_requested_tree() {
        let dir = std::env::temp_dir().join(format!("cv-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let mut data = tar::Builder::new(bzip2::write::BzEncoder::new(
            Vec::new(),
            bzip2::Compression::fast(),
        ));
        let mut hdr = tar::Header::new_gnu();
        hdr.set_mode(0o644);
        hdr.set_size(2);
        data.append_data(&mut hdr, "model/tokens.txt", &b"ok"[..])
            .unwrap();
        let bytes = data.into_inner().unwrap().finish().unwrap();
        assert!(extract(bytes.as_slice(), &dir, "other").is_err());
        assert!(extract(&b"bad"[..], &dir, "model").is_err());
        extract(bytes.as_slice(), &dir, "model").unwrap();
        assert_eq!(std::fs::read(dir.join("model/tokens.txt")).unwrap(), b"ok");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
