//! Finding the main colors of a picture, for effects to use.

use rexf::{Color, InterpolationSpace as Space};
use rgb_core::Rgb;

/// As many colors as are taken from one picture. More make most effects look restless.
const MOST: usize = 5;
/// Below this an Oklab color looks grey.
const GREY: f64 = 0.04;

/// Pixels that are nearly the same color: how many, and their average in Oklab.
#[derive(Clone, Copy)]
struct Group {
    count: f64,
    color: Color,
}

/// The main colors of a picture given as red, green, blue and alpha, in the order of the rainbow.
/// Nothing if all of it is transparent.
///
/// They are not the picture's exact colors. On lights a pale color looks white and a dark one is
/// hardly there, so colors are made stronger, and greys are left out unless there is nothing else.
/// If there are fewer than `least`, dimmer ones are added.
pub fn main_colors(pixels: &[u8], least: usize, most: usize) -> Vec<Color> {
    let mut groups = groups(pixels);
    let all: f64 = groups.iter().map(|g| g.count).sum();
    let colorful: f64 = groups.iter().filter(|g| strength(g.color) >= GREY).map(|g| g.count).sum();
    let grey = colorful < all * 0.01;
    if !grey {
        groups.retain(|g| strength(g.color) >= GREY);
    }
    // How much of the picture is close to each color. A small but strong color is as striking as
    // a large pale one.
    let mut scores: Vec<f64> = groups
        .iter()
        .map(|g| {
            let near: f64 =
                groups.iter().map(|o| o.count * closeness(g.color, o.color, 0.05)).sum();
            near.powf(0.6) * if grey { 1.0 } else { strength(g.color) }
        })
        .collect();

    let mut found: Vec<Color> = Vec::new();
    let mut enough = 0.0;
    while found.len() < most.min(MOST) {
        let best = (0..groups.len()).max_by(|a, b| scores[*a].total_cmp(&scores[*b]));
        let Some(best) = best.filter(|b| scores[*b] > enough) else { break };
        if found.is_empty() {
            enough = scores[best] * 0.12;
        }
        let center = groups[best].color;
        for (score, group) in scores.iter_mut().zip(&groups) {
            *score *= 1.0 - closeness(center, group.color, 0.085);
        }
        scores[best] = 0.0;
        let color = Space::Oklab.encode(for_lights(average(&groups, center), grey));
        // Two that differ in the picture may not once they are stronger.
        if found.iter().all(|f| distance(*f, color) > 0.07) {
            found.push(color);
        }
    }

    if grey {
        found.sort_by(|a, b| b.r.total_cmp(&a.r));
    } else {
        sort_by_hue(&mut found);
    }
    let mut colors: Vec<Color> = found.iter().map(|c| Space::Oklab.decode(*c)).collect();
    if let Some(first) = colors.first().copied() {
        for i in colors.len()..least {
            colors.push(scale(first, 0.15 / (i as f64)));
        }
    }
    colors.iter().map(|c| Color::from_rgb8(c.to_rgb8())).collect()
}

/// The color of each of `columns` parts of a picture, from left to right, for lights that show
/// what is on a screen. `pixels` are red, green, blue and alpha, in rows of `width`.
///
/// A plain average of a scene is nearly always a pale brown. Here colorful and bright spots decide
/// the hue, all of it the brightness, and some of the white is taken out as in [`main_colors`]. A
/// white page stays white.
pub fn across(pixels: &[u8], width: usize, columns: usize) -> Vec<Rgb> {
    let mut parts = vec![([0.0; 3], 0.0, 0.0, 0.0); columns];
    let light: [f64; 256] = std::array::from_fn(|v| (v as f64 / 255.0).powf(2.2));
    for row in pixels.chunks_exact((width * 4).max(1)) {
        for (x, pixel) in row.as_chunks::<4>().0.iter().enumerate() {
            let rgb = [pixel[0], pixel[1], pixel[2]].map(|v| light[usize::from(v)]);
            let high = rgb.iter().copied().fold(0.0, f64::max);
            let low = rgb.iter().copied().fold(1.0, f64::min);
            let weight = 0.01 + 0.15 * high + (high - low);
            let (sum, weights, brightness, count) = &mut parts[x * columns / width];
            sum.iter_mut().zip(rgb).for_each(|(s, v)| *s += v * weight);
            *weights += weight;
            *brightness += high;
            *count += 1.0;
        }
    }
    let color = |(sum, weights, brightness, count): ([f64; 3], f64, f64, f64)| {
        if count == 0.0 {
            return Rgb::BLACK;
        }
        let mean = sum.map(|v| v / weights);
        let high = mean.iter().copied().fold(0.0, f64::max);
        if high <= 0.0 {
            return Rgb::BLACK;
        }
        let low = mean.iter().copied().fold(1.0, f64::min);
        // The less of a color it is, the less white is taken out.
        let white = low * (2.0 * (high - low) / high).min(1.0) * 0.8;
        let bright = (high * brightness / count).sqrt();
        let part = |v: f64| (v - white) / (high - white) * bright;
        mean.map(|v| (part(v).powf(1.0 / 2.2) * 255.0).round() as u8).into()
    };
    parts.into_iter().map(color).collect()
}

fn groups(pixels: &[u8]) -> Vec<Group> {
    let none = Group { count: 0.0, color: Color::BLACK };
    let mut groups = vec![none; 1 << 12];
    for pixel in pixels.as_chunks::<4>().0 {
        let [r, g, b, a] = *pixel;
        if a < 128 {
            continue;
        }
        let place = |v: u8| usize::from(v >> 4);
        let group = &mut groups[place(r) << 8 | place(g) << 4 | place(b)];
        let c = Color::from_rgb8([r, g, b]);
        group.count += 1.0;
        group.color.r += c.r;
        group.color.g += c.g;
        group.color.b += c.b;
    }
    groups.retain(|g| g.count > 0.0);
    for g in &mut groups {
        let (c, n) = (g.color, g.count);
        g.color = Space::Oklab.encode(Color::rgb(c.r / n, c.g / n, c.b / n));
    }
    groups
}

// In Oklab, `r` is the lightness, and `g` and `b` tell the hue and how strong it is.

fn strength(c: Color) -> f64 {
    c.g.hypot(c.b)
}

/// Lightness counts for less, as a lit and a shaded side are the same color to people.
fn distance(a: Color, b: Color) -> f64 {
    ((a.r - b.r) * 0.4).hypot((a.g - b.g).hypot(a.b - b.b))
}

/// 1 for the same color, falling to 0 over a distance of a few times `reach`.
fn closeness(a: Color, b: Color, reach: f64) -> f64 {
    (-(distance(a, b) / reach).powi(2)).exp()
}

fn average(groups: &[Group], center: Color) -> Color {
    let (mut sum, mut all) = ([0.0; 3], 0.0);
    for g in groups {
        let weight = g.count * closeness(center, g.color, 0.05);
        all += weight;
        for (s, v) in sum.iter_mut().zip([g.color.r, g.color.g, g.color.b]) {
            *s += v * weight;
        }
    }
    Space::Oklab.decode(Color::rgb(sum[0] / all, sum[1] / all, sum[2] / all))
}

/// Takes most of the white out of a color, and brightens it if it is dark.
fn for_lights(c: Color, grey: bool) -> Color {
    let c = Space::LinearSrgb.encode(c);
    let (low, high) = (c.r.min(c.g).min(c.b), c.r.max(c.g).max(c.b));
    if high <= 0.0 {
        return Color::BLACK;
    }
    let white = if grey { 0.0 } else { low * 0.9 };
    let bright = if grey { high } else { high.sqrt().max(0.5) };
    let part = |v: f64| (v - white) / (high - white) * bright;
    Space::LinearSrgb.decode(Color::rgb(part(c.r), part(c.g), part(c.b)))
}

fn scale(c: Color, by: f64) -> Color {
    let c = Space::LinearSrgb.encode(c);
    Space::LinearSrgb.decode(Color::rgb(c.r * by, c.g * by, c.b * by))
}

/// Neighbors in hue blend without turning grey. Starts after the widest gap, so that the first and
/// last are the two least alike.
fn sort_by_hue(colors: &mut [Color]) {
    let hue = |c: &Color| c.b.atan2(c.g);
    colors.sort_by(|a, b| hue(a).total_cmp(&hue(b)));
    let n = colors.len();
    let gap = |i: &usize| {
        (hue(&colors[*i]) - hue(&colors[(i + n - 1) % n])).rem_euclid(std::f64::consts::TAU)
    };
    if let Some(start) = (0..n).max_by(|a, b| gap(a).total_cmp(&gap(b))) {
        colors.rotate_left(start);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(parts: &[([u8; 4], usize)]) -> Vec<u8> {
        parts.iter().flat_map(|(c, n)| std::iter::repeat_n(*c, *n).flatten()).collect()
    }

    fn found(parts: &[([u8; 4], usize)], least: usize, most: usize) -> Vec<String> {
        main_colors(&picture(parts), least, most).iter().map(|c| c.to_string()).collect()
    }

    #[test]
    fn strong_colors_come_through_in_the_order_of_the_rainbow() {
        let parts = [
            ([255, 255, 255, 255], 9000),
            ([20, 20, 22, 255], 4000),
            ([0, 60, 255, 255], 900),
            ([255, 0, 0, 255], 700),
            ([0, 200, 60, 255], 300),
            ([255, 0, 255, 10], 5000),
        ];
        let colors = found(&parts, 2, 12);
        assert_eq!(colors.len(), 3, "no white, black or transparent: {colors:?}");
        let mut turned = colors.clone();
        turned.rotate_left(colors.iter().position(|c| c == "#ff0000").unwrap());
        assert_eq!(turned, ["#ff0000", "#00e245", "#003cff"]);
        assert_eq!(found(&parts, 2, 2).len(), 2, "as many as an effect takes");
    }

    #[test]
    fn pale_and_dark_colors_are_made_stronger() {
        for color in [[250, 190, 200, 255], [40, 8, 12, 255]] {
            let c = main_colors(&picture(&[(color, 100)]), 1, 5)[0];
            assert!(c.r > 0.6 && c.g < c.r * 0.7 && c.b < c.r * 0.75, "{color:?} became {c}");
        }
    }

    #[test]
    fn a_screen_is_read_from_left_to_right() {
        // A dull scene with a spot of blue, a white page, and nothing.
        let dull = [[90, 84, 80, 255]; 10];
        let mut scene = dull;
        scene[..3].fill([0, 40, 230, 255]);
        let row =
            |i: usize| [scene[i], dull[i], [255; 4], [255; 4], [0, 0, 0, 255], [0, 0, 0, 255]];
        let pixels: Vec<u8> = (0..10).flat_map(row).flatten().collect();
        let [left, page, black] = across(&pixels, 6, 3)[..] else { panic!("three parts") };
        assert!(left.b > 120 && left.r < left.b / 2, "{left:?}");
        assert!(page.r > 250 && page.g > 250 && page.b > 250, "{page:?}");
        assert_eq!(black, Rgb::BLACK);
        assert_eq!(across(&[], 0, 2), [Rgb::BLACK; 2]);
        assert_eq!(across(&[255; 8], 2, 4).len(), 4, "more parts than pixels");
    }

    #[test]
    fn pictures_with_little_to_find_still_give_enough() {
        assert_eq!(found(&[([255, 0, 0, 255], 50)], 2, 5), ["#ff0000", "#6c0000"]);
        assert_eq!(found(&[([255, 255, 255, 255], 50)], 2, 5)[0], "#ffffff");
        let black = found(&[([0, 0, 0, 255], 50)], 3, 5);
        assert_eq!(black, ["#000000"; 3]);
        assert!(found(&[([255, 0, 0, 0], 50)], 2, 5).is_empty());
        assert!(main_colors(&[], 2, 5).is_empty());
    }
}
