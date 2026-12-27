//! The project's own icons, read from `assets/icons`.

use rgb_core::{Category, DeviceInfo};
use rune::{Color, El, LineCap, Shape, el};

macro_rules! svg {
    ($name:literal) => {
        include_str!(concat!("../../../assets/icons/", $name, ".svg"))
    };
}

fn source(category: Category) -> &'static str {
    match category {
        Category::GraphicsCard => svg!("graphics-card"),
        Category::Motherboard => svg!("motherboard"),
        Category::Memory => svg!("memory"),
        Category::Keyboard => svg!("keyboard"),
        Category::Mouse => svg!("mouse"),
        Category::Headset => svg!("headset"),
        Category::Fan => svg!("fan"),
        Category::LedStrip => svg!("led-strip"),
        Category::Controller => svg!("controller"),
        Category::Case => svg!("case"),
        Category::CpuCooler => svg!("cpu-cooler"),
        Category::Unknown => svg!("unknown"),
    }
}

/// Draws the `<path>` elements of one of our own 24 × 24 outline icons.
fn outline(svg: &str, size: f32, color: Color) -> El {
    let paths = svg.split(" d=\"").skip(1).filter_map(|rest| rest.split('"').next());
    let shape = paths.fold(Shape::new(), |s, d| s.stroke_svg(d, 1.6, LineCap::Round, color));
    el().size(size, size).shape(shape.view_box(24.0, 24.0)).a11y_hidden()
}

/// A device's picture. `info.icon` may name a model-specific image one day; there are none yet,
/// so every device gets the icon of its category.
pub fn device(info: &DeviceInfo, size: f32, color: Color) -> El {
    outline(source(info.category), size, color)
}

pub fn play(size: f32, color: Color) -> El {
    glyph(
        "M8.5 5.8v12.4a.9.9 0 0 0 1.4.75l9-6.2a.9.9 0 0 0 0-1.5l-9-6.2a.9.9 0 0 0-1.4.75Z",
        size,
        color,
    )
}

pub fn pause(size: f32, color: Color) -> El {
    glyph("M7 5h3v14h-3ZM14 5h3v14h-3Z", size, color)
}

fn glyph(d: &str, size: f32, color: Color) -> El {
    let shape = Shape::new().fill_svg(d, color).view_box(24.0, 24.0);
    el().size(size, size).shape(shape).a11y_hidden()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_category_has_a_distinct_icon() {
        for (i, a) in Category::ALL.iter().enumerate() {
            assert!(source(*a).contains("<path d=\""), "{a:?}");
            assert!(Category::ALL[..i].iter().all(|b| source(*b) != source(*a)), "{a:?}");
        }
    }
}
