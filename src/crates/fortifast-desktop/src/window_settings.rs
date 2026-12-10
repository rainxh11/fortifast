use crate::{store::data_dir, theme::metric};
use gpui_kit::{Pixels, px};
use std::io::Read;

pub fn load_height() -> Pixels {
    let height = (|| {
        let file = std::fs::File::open(data_dir().ok()?.join("window-height")).ok()?;
        let mut contents = String::new();
        file.take(32).read_to_string(&mut contents).ok()?;
        contents
            .trim()
            .parse::<f32>()
            .ok()
            .filter(|height| height.is_finite() && *height >= metric::WINDOW_MIN_HEIGHT)
    })();
    px(height.unwrap_or(metric::WINDOW_DEFAULT_HEIGHT))
}

pub fn save_height(height: Pixels) -> anyhow::Result<()> {
    let height = height.as_f32();
    if !height.is_finite() || height <= 0. {
        return Ok(());
    }
    let directory = data_dir()?;
    std::fs::create_dir_all(&directory)?;
    let temporary = directory.join("window-height.tmp");
    let height = height.round().max(metric::WINDOW_MIN_HEIGHT);
    std::fs::write(&temporary, height.to_string())?;
    std::fs::rename(temporary, directory.join("window-height"))?;
    Ok(())
}
