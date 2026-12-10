use anyhow::{Context, Result, ensure};
use std::path::Path;
pub fn image(path: &Path) -> Result<String> {
    ensure!(
        std::fs::metadata(path)?.len() <= 24 * 1024 * 1024,
        "QR image exceeds 24 MiB"
    );
    let mut reader = image::ImageReader::open(path)?.with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    pixels(
        reader
            .decode()
            .context("Cannot decode QR image")?
            .to_luma8(),
    )
}
pub fn pixels(image: image::GrayImage) -> Result<String> {
    let mut image = rqrr::PreparedImage::prepare(image);
    let mut uris = Vec::new();
    for grid in image.detect_grids() {
        if let Ok((_, text)) = grid.decode()
            && fortifast_core::otp::Totp::parse(text.trim()).is_ok()
        {
            uris.push(text.trim().to_owned());
        }
    }
    ensure!(
        uris.len() <= 1,
        "Multiple OTP QR codes found; frame one code at a time"
    );
    uris.pop()
        .context("No valid TOTP QR code found. Move the frame over one complete QR code.")
}

#[cfg(test)]
pub mod tests {
    pub const URI: &str =
        "otpauth://totp/Synthetic:test?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&issuer=Synthetic";
    pub fn fixture() -> image::GrayImage {
        let code = qrcode::QrCode::new(URI).unwrap();
        let width = code.width();
        let scale = 6;
        let extent = (width + 8) * scale;
        image::GrayImage::from_fn(extent as u32, extent as u32, |x, y| {
            let x = x as usize / scale;
            let y = y as usize / scale;
            let black = x >= 4
                && y >= 4
                && x < width + 4
                && y < width + 4
                && code[(x - 4, y - 4)] == qrcode::Color::Dark;
            image::Luma([if black { 0 } else { 255 }])
        })
    }
    #[test]
    fn decodes_qr_image_and_rejects_unrelated_pixels() {
        assert_eq!(super::pixels(fixture()).unwrap(), URI);
        let file = tempfile::Builder::new().suffix(".png").tempfile().unwrap();
        fixture().save(file.path()).unwrap();
        assert_eq!(super::image(file.path()).unwrap(), URI);
        assert!(super::pixels(image::GrayImage::from_pixel(100, 100, image::Luma([255]))).is_err());
    }
}
