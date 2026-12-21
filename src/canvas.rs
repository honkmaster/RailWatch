use fontdue::{Font, FontSettings};
use std::fs::File;
use std::io::{BufWriter, Cursor};

pub struct Canvas {
    pub width: usize,
    pub height: usize,
    pixels: Vec<u8>,
    font: Font,
}

impl Canvas {
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            pixels: vec![245; width * height],
            font: Font::from_bytes(
                include_bytes!("../assets/Inter.ttf") as &[u8],
                FontSettings::default(),
            )
            .expect("bundled font"),
        }
    }

    fn pixel(&mut self, x: i32, y: i32, color: u8, alpha: u8) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return;
        }
        let p = &mut self.pixels[y as usize * self.width + x as usize];
        *p = ((u32::from(*p) * (255 - u32::from(alpha)) + u32::from(color) * u32::from(alpha))
            / 255) as u8;
    }

    pub fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, color: u8) {
        for yy in y.max(0)..(y + h).min(self.height as i32) {
            for xx in x.max(0)..(x + w).min(self.width as i32) {
                self.pixel(xx, yy, color, 255);
            }
        }
    }

    pub fn circle(&mut self, x: i32, y: i32, radius: i32, color: u8) {
        for dy in -radius..=radius {
            for dx in -radius..=radius {
                if dx * dx + dy * dy <= radius * radius {
                    self.pixel(x + dx, y + dy, color, 255);
                }
            }
        }
    }

    pub fn line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, thickness: i32, color: u8) {
        let steps = (x1 - x0).abs().max((y1 - y0).abs()).max(1);
        for i in 0..=steps {
            let x = x0 + (x1 - x0) * i / steps;
            let y = y0 + (y1 - y0) * i / steps;
            self.circle(x, y, thickness, color);
        }
    }

    pub fn ellipse(&mut self, cx: i32, cy: i32, rx: i32, ry: i32, color: u8) {
        for dy in -ry..=ry {
            for dx in -rx..=rx {
                if (dx * dx * ry * ry) + (dy * dy * rx * rx) <= rx * rx * ry * ry {
                    self.pixel(cx + dx, cy + dy, color, 255);
                }
            }
        }
    }

    pub fn train_icon(&mut self, x: i32, y: i32) {
        let ink = 25;
        let paper = 245;
        let s = |value: i32| (value * 4 + 1) / 3;
        // Front-facing train, scaled to remain legible on the PW2.
        self.ellipse(x + s(18), y + s(15), s(16), s(15), ink);
        self.rect(x + s(2), y + s(15), s(33), s(17), ink);
        self.ellipse(x + s(18), y + s(31), s(16), s(7), ink);
        self.ellipse(x + s(18), y + s(12), s(11), s(8), paper);
        self.ellipse(x + s(10), y + s(24), s(3), s(2), paper);
        self.ellipse(x + s(26), y + s(24), s(3), s(2), paper);
        self.line(x + s(4), y + s(28), x + s(11), y + s(32), 1, paper);
        self.line(x + s(11), y + s(32), x + s(25), y + s(32), 1, paper);
        self.line(x + s(25), y + s(32), x + s(32), y + s(28), 1, paper);
        self.rect(x + s(9), y + s(39), s(19), s(2), ink);
    }

    pub fn text_width(&self, text: &str, size: f32) -> f32 {
        text.chars()
            .map(|ch| self.font.metrics(ch, size).advance_width)
            .sum()
    }

    pub fn text(&mut self, text: &str, x: i32, baseline: i32, size: f32, color: u8) {
        let mut pen = x as f32;
        for ch in text.chars() {
            let (metrics, bitmap) = self.font.rasterize(ch, size);
            let x0 = pen as i32 + metrics.xmin;
            let y0 = baseline - metrics.height as i32 - metrics.ymin;
            for y in 0..metrics.height {
                for x in 0..metrics.width {
                    self.pixel(
                        x0 + x as i32,
                        y0 + y as i32,
                        color,
                        bitmap[y * metrics.width + x],
                    );
                }
            }
            pen += metrics.advance_width;
        }
    }

    pub fn text_right(&mut self, text: &str, right: i32, baseline: i32, size: f32, color: u8) {
        let x = right - self.text_width(text, size).ceil() as i32;
        self.text(text, x, baseline, size, color);
    }

    /// Composite a supplied light-background logo as neutral black ink. Bright
    /// pixels become transparent, so the image fits the e-ink background.
    pub fn logo(
        &mut self,
        source: &[u8],
        x: i32,
        y: i32,
        width: usize,
        height: usize,
    ) -> Result<(), String> {
        self.logo_with_ink(source, x, y, width, height, 25)
    }

    pub fn logo_with_ink(
        &mut self,
        source: &[u8],
        x: i32,
        y: i32,
        width: usize,
        height: usize,
        color: u8,
    ) -> Result<(), String> {
        let mut decoder = png::Decoder::new(Cursor::new(source));
        decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
        let mut pixels = vec![0; reader.output_buffer_size()];
        let info = reader.next_frame(&mut pixels).map_err(|e| e.to_string())?;
        let source_width = info.width as usize;
        let source_height = info.height as usize;
        let channels = match info.color_type {
            png::ColorType::Rgb => 3,
            png::ColorType::Rgba => 4,
            png::ColorType::Grayscale => 1,
            png::ColorType::GrayscaleAlpha => 2,
            _ => return Err("unsupported logo format".into()),
        };
        for dy in 0..height {
            for dx in 0..width {
                let mut ink = 0u32;
                let mut samples = 0u32;
                let x0 = dx * source_width / width;
                let x1 = ((dx + 1) * source_width / width)
                    .max(x0 + 1)
                    .min(source_width);
                let y0 = dy * source_height / height;
                let y1 = ((dy + 1) * source_height / height)
                    .max(y0 + 1)
                    .min(source_height);
                for sy in y0..y1 {
                    for sx in x0..x1 {
                        let index = (sy * source_width + sx) * channels;
                        let (darkest, alpha) = match channels {
                            4 => (
                                pixels[index].min(pixels[index + 1]).min(pixels[index + 2]),
                                pixels[index + 3],
                            ),
                            3 => (
                                pixels[index].min(pixels[index + 1]).min(pixels[index + 2]),
                                255,
                            ),
                            2 => (pixels[index], pixels[index + 1]),
                            _ => (pixels[index], 255),
                        };
                        let strength = if darkest > 220 {
                            0
                        } else {
                            ((255 - darkest) as u32 * 2).min(255)
                        };
                        ink += strength * u32::from(alpha) / 255;
                        samples += 1;
                    }
                }
                if let Some(average) = ink.checked_div(samples) {
                    self.pixel(x + dx as i32, y + dy as i32, color, average as u8);
                }
            }
        }
        Ok(())
    }

    pub fn bold(&mut self, text: &str, x: i32, baseline: i32, size: f32, color: u8) {
        self.text(text, x, baseline, size, color);
        self.text(text, x + 1, baseline, size, color);
        self.text(text, x + 2, baseline, size, color);
    }

    pub fn save(&self, path: &str) -> Result<(), String> {
        self.save_pixels(path, self.width, self.height, &self.pixels)
    }

    /// Rotate clockwise into the portrait framebuffer without changing its mode.
    pub fn save_rotated(&self, path: &str) -> Result<(), String> {
        let mut pixels = vec![0; self.width * self.height];
        for y in 0..self.height {
            for x in 0..self.width {
                pixels[x * self.height + (self.height - 1 - y)] = self.pixels[y * self.width + x];
            }
        }
        self.save_pixels(path, self.height, self.width, &pixels)
    }

    fn save_pixels(
        &self,
        path: &str,
        width: usize,
        height: usize,
        pixels: &[u8],
    ) -> Result<(), String> {
        let file = File::create(path).map_err(|e| e.to_string())?;
        let mut encoder = png::Encoder::new(BufWriter::new(file), width as u32, height as u32);
        encoder.set_color(png::ColorType::Grayscale);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
        writer.write_image_data(pixels).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotated_png_has_expected_size_and_pixels() {
        let mut c = Canvas::new(3, 2);
        c.rect(0, 0, 1, 1, 0);
        c.rect(2, 1, 1, 1, 100);
        let path =
            std::env::temp_dir().join(format!("railwatch-rotation-{}.png", std::process::id()));
        c.save_rotated(path.to_str().unwrap()).unwrap();
        let decoder = png::Decoder::new(File::open(&path).unwrap());
        let mut reader = decoder.read_info().unwrap();
        let mut pixels = vec![0; reader.output_buffer_size()];
        let info = reader.next_frame(&mut pixels).unwrap();
        assert_eq!((info.width, info.height), (2, 3));
        assert_eq!(pixels, vec![245, 0, 245, 245, 100, 245]);
        std::fs::remove_file(path).unwrap();
    }
}
