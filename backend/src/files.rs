//! Turning uploaded files into something the LLM can read: PDF text, or downscaled JPEG images.

use std::{io::Cursor, path::Path};

use anyhow::{Context, bail};
use image::{DynamicImage, ImageDecoder, ImageReader, codecs::jpeg::JpegEncoder, imageops::FilterType};

/// Detects the file type from its first bytes (we don't trust the client's content type).
pub fn sniff_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"%PDF") {
        return Some("application/pdf");
    }
    match image::guess_format(bytes).ok()? {
        image::ImageFormat::Jpeg => Some("image/jpeg"),
        image::ImageFormat::Png => Some("image/png"),
        image::ImageFormat::WebP => Some("image/webp"),
        image::ImageFormat::Gif => Some("image/gif"),
        image::ImageFormat::Tiff => Some("image/tiff"),
        image::ImageFormat::Bmp => Some("image/bmp"),
        _ => None,
    }
}

pub fn extension_for(mime: &str) -> &'static str {
    match mime {
        "application/pdf" => "pdf",
        "image/jpeg" => "jpg",
        "image/png" => "png",
        "image/webp" => "webp",
        "image/gif" => "gif",
        "image/tiff" => "tiff",
        "image/bmp" => "bmp",
        _ => "bin",
    }
}

/// Text layer of a PDF via poppler's `pdftotext`. Empty for scanned PDFs.
pub async fn pdf_text(path: &Path) -> anyhow::Result<String> {
    let out = tokio::process::Command::new("pdftotext")
        .arg("-layout")
        .arg(path)
        .arg("-")
        .output()
        .await
        .context("running pdftotext (is poppler-utils installed?)")?;
    if !out.status.success() {
        bail!("pdftotext failed: {}", String::from_utf8_lossy(&out.stderr));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Whether the PDF text layer looks like a real receipt rather than nothing / garbage.
pub fn pdf_text_is_usable(text: &str) -> bool {
    let alnum = text.chars().filter(|c| c.is_alphanumeric()).count();
    let digits = text.chars().filter(|c| c.is_ascii_digit()).count();
    alnum >= 40 && digits >= 5
}

/// Renders the first pages of a PDF to PNG bytes via poppler's `pdftoppm`.
pub async fn pdf_to_images(path: &Path, max_pages: u32) -> anyhow::Result<Vec<Vec<u8>>> {
    let dir = tempfile::tempdir()?;
    let prefix = dir.path().join("page");
    let out = tokio::process::Command::new("pdftoppm")
        .args(["-r", "200", "-png", "-f", "1", "-l", &max_pages.to_string()])
        .arg(path)
        .arg(&prefix)
        .output()
        .await
        .context("running pdftoppm (is poppler-utils installed?)")?;
    if !out.status.success() {
        bail!("pdftoppm failed: {}", String::from_utf8_lossy(&out.stderr));
    }
    let mut pages: Vec<_> = std::fs::read_dir(dir.path())?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .collect();
    pages.sort();
    pages.into_iter().map(|p| Ok(std::fs::read(p)?)).collect()
}

/// Decodes an image, applies EXIF rotation, scales it to at most `max_pixels` and re-encodes as JPEG.
pub fn prepare_image(bytes: &[u8], max_pixels: u32) -> anyhow::Result<Vec<u8>> {
    let mut decoder = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()?
        .into_decoder()
        .context("unsupported image")?;
    let orientation = decoder.orientation().ok();
    let mut img = DynamicImage::from_decoder(decoder).context("decoding image")?;
    if let Some(o) = orientation {
        img.apply_orientation(o);
    }

    let (w, h) = (img.width() as f64, img.height() as f64);
    let pixels = w * h;
    if pixels > max_pixels as f64 {
        let scale = (max_pixels as f64 / pixels).sqrt();
        let (nw, nh) = ((w * scale).round() as u32, (h * scale).round() as u32);
        img = img.resize_exact(nw.max(1), nh.max(1), FilterType::Lanczos3);
    }

    let rgb = img.to_rgb8();
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, 88).encode_image(&rgb)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downscales_by_total_pixels_and_keeps_aspect() {
        // A tall, narrow "receipt": 400 x 4000 = 1.6 MP.
        let img = DynamicImage::new_rgb8(400, 4000);
        let mut png = Vec::new();
        img.write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        assert_eq!(sniff_mime(&png), Some("image/png"));

        let jpeg = prepare_image(&png, 400_000).unwrap();
        let out = image::load_from_memory(&jpeg).unwrap();
        assert_eq!((out.width(), out.height()), (200, 2000));
    }

    #[test]
    fn usable_pdf_text() {
        assert!(!pdf_text_is_usable("   \n\x0c"));
        assert!(pdf_text_is_usable("KIWI MAJORSTUEN\nMELK 1L 24,90\nBRØD 39,90\nTOTALT 64,80"));
    }
}
