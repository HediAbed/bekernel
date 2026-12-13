use super::error::DiskError;
use super::http::{HttpDisk, open_base};
use super::layer::{LAYER_HEAD_BYTES, verify_layer_head};
use super::set::Disk;
use crate::platform::Env;

pub async fn open_layer(env: &Env, url: &str, size: u64) -> Result<Disk, DiskError> {
    let base = open_base(env, url).await?;
    if base.size() != size {
        return Err(DiskError::LayerSize { url: url.to_owned(), actual: base.size(), listed: size });
    }
    let disk = HttpDisk::new(base);
    let head_length = usize::try_from(disk.size().min(LAYER_HEAD_BYTES)).unwrap_or_default();
    let head = disk.read_head(head_length).await?;
    verify_layer_head(&head, url, &mut |line| env.runtime.log(line))?;
    Ok(Disk::Http(disk))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{Fake, finished};

    const URL: &str = "http://host/image/base.erofs";
    const MAGIC_AT: usize = 1024;
    const LABEL_AT: usize = MAGIC_AT + 64;
    const LAYER_BYTES: usize = 300_000;

    fn erofs(label: &[u8]) -> Vec<u8> {
        let mut image: Vec<u8> = (0..LAYER_BYTES).map(|index| u8::try_from(index % 253).unwrap()).collect();
        image[MAGIC_AT..MAGIC_AT + 4].copy_from_slice(&0xe0f5_e1e2_u32.to_le_bytes());
        image[LABEL_AT..LABEL_AT + 16].fill(0);
        image[LABEL_AT..LABEL_AT + label.len()].copy_from_slice(label);
        image
    }

    fn open(fake: &std::rc::Rc<Fake>, size: u64) -> Result<Disk, DiskError> {
        let env = fake.env();
        finished(&env.clone(), async move { open_layer(&env, URL, size).await })
    }

    #[test]
    fn a_layer_of_the_listed_size_with_the_expected_label_opens_read_only_without_a_note() {
        let fake = Fake::new(1 << 16);
        fake.serve(erofs(b"kwroot"));
        let disk = open(&fake, LAYER_BYTES as u64).unwrap();
        let facts = disk.facts();
        assert_eq!((facts.size, facts.read_only), (LAYER_BYTES as u64 / 512 * 512, true));
        assert!(fake.logs.borrow().is_empty());
    }

    #[test]
    fn a_layer_with_another_label_opens_and_the_note_names_the_layer() {
        let fake = Fake::new(1 << 16);
        fake.serve(erofs(b"other"));
        open(&fake, LAYER_BYTES as u64).unwrap();
        assert_eq!(
            *fake.logs.borrow(),
            [format!(
                "[host] layer: {URL} is labelled \"other\", not \"kwroot\": the base initramfs will not find it"
            )]
        );
    }

    #[test]
    fn a_layer_whose_size_differs_from_the_manifest_is_refused_with_both_sizes() {
        let fake = Fake::new(1 << 16);
        fake.serve(erofs(b"kwroot"));
        let error = open(&fake, 1_000_000).unwrap_err().to_string();
        assert_eq!(error, format!("{URL}: the layer has {LAYER_BYTES} bytes, the manifest lists 1000000"));
    }

    #[test]
    fn a_file_that_is_not_an_erofs_image_is_refused_by_name() {
        let fake = Fake::new(1 << 16);
        let mut text = erofs(b"kwroot");
        text[MAGIC_AT..MAGIC_AT + 4].fill(0);
        fake.serve(text);
        assert_eq!(
            open(&fake, LAYER_BYTES as u64).unwrap_err().to_string(),
            format!("{URL} is not an erofs image")
        );
    }

    #[test]
    fn a_server_without_range_support_is_refused() {
        let fake = Fake::new(1 << 16);
        fake.serve(erofs(b"kwroot"));
        fake.server.borrow_mut().ranges = false;
        assert!(
            open(&fake, LAYER_BYTES as u64)
                .unwrap_err()
                .to_string()
                .ends_with("server does not support Range requests")
        );
    }
}
