use fontdue::{Font, FontSettings};
use std::fs::File;
use std::io::BufWriter;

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
            ).expect("bundled font"),
        }
    }

    fn pixel(&mut self, x: i32, y: i32, color: u8, alpha: u8) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return;
        }
        let p = &mut self.pixels[y as usize * self.width + x as usize];
        *p = ((u32::from(*p) * (255 - u32::from(alpha)) + u32::from(color) * u32::from(alpha)) / 255) as u8;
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

    pub fn train_icon(&mut self, x: i32, y: i32) {
        let ink = 25;
        // Rounded outer carriage, drawn as two overlapping capsules.
        self.rect(x + 5, y + 9, 26, 22, ink);
        self.circle(x + 18, y + 10, 13, ink);
        self.circle(x + 18, y + 31, 13, ink);
        self.rect(x + 9, y + 11, 18, 19, 245);
        self.circle(x + 18, y + 11, 9, 245);
        self.circle(x + 18, y + 30, 9, 245);
        self.circle(x + 13, y + 30, 2, ink);
        self.circle(x + 23, y + 30, 2, ink);
        self.line(x + 10, y + 42, x + 7, y + 48, 1, ink);
        self.line(x + 26, y + 42, x + 29, y + 48, 1, ink);
    }

    pub fn text_width(&self, text: &str, size: f32) -> f32 {
        text.chars().map(|ch| self.font.metrics(ch, size).advance_width).sum()
    }

    pub fn text(&mut self, text: &str, x: i32, baseline: i32, size: f32, color: u8) {
        let mut pen = x as f32;
        for ch in text.chars() {
            let (metrics, bitmap) = self.font.rasterize(ch, size);
            let x0 = pen as i32 + metrics.xmin;
            let y0 = baseline - metrics.height as i32 - metrics.ymin;
            for y in 0..metrics.height {
                for x in 0..metrics.width {
                    self.pixel(x0 + x as i32, y0 + y as i32, color, bitmap[y * metrics.width + x]);
                }
            }
            pen += metrics.advance_width;
        }
    }

    pub fn text_right(&mut self, text: &str, right: i32, baseline: i32, size: f32, color: u8) {
        let x = right - self.text_width(text, size).ceil() as i32;
        self.text(text, x, baseline, size, color);
    }

    pub fn bold(&mut self, text: &str, x: i32, baseline: i32, size: f32, color: u8) {
        self.text(text, x, baseline, size, color);
        self.text(text, x + 1, baseline, size, color);
        self.text(text, x + 2, baseline, size, color);
    }

    pub fn save(&self, path: &str) -> Result<(), String> {
        let file = File::create(path).map_err(|e| e.to_string())?;
        let mut encoder = png::Encoder::new(BufWriter::new(file), self.width as u32, self.height as u32);
        encoder.set_color(png::ColorType::Grayscale);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
        writer.write_image_data(&self.pixels).map_err(|e| e.to_string())
    }
}
