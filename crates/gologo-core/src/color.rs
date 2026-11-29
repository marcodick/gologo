//! Pen colors: names (`color "red"`) or three 0-255 numbers (`rgb(100, 234, 17)`).

/// An sRGB color.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const BLACK: Rgb = Rgb { r: 0, g: 0, b: 0 };
    pub const WHITE: Rgb = Rgb {
        r: 255,
        g: 255,
        b: 255,
    };

    pub const fn new(r: u8, g: u8, b: u8) -> Rgb {
        Rgb { r, g, b }
    }

    /// `#rrggbb`
    pub fn to_hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }
}

/// Builds a color from three numbers, each between 0 and 255 (fractions are
/// rounded to the nearest whole number).
pub fn from_channels(r: f64, g: f64, b: f64) -> Result<Rgb, String> {
    fn channel(name: &str, v: f64) -> Result<u8, String> {
        if !v.is_finite() || !(-0.5..255.5).contains(&v) {
            return Err(format!(
                "rgb numbers must be between 0 and 255, but {} is {}",
                name,
                crate::fmt::format_number(v)
            ));
        }
        Ok(v.round().clamp(0.0, 255.0) as u8)
    }
    Ok(Rgb::new(
        channel("red", r)?,
        channel("green", g)?,
        channel("blue", b)?,
    ))
}

/// Looks up a color by name (case-insensitive; spaces, `_` and `-` are
/// ignored, so "Light Blue" == "lightblue").
pub fn from_name(name: &str) -> Option<Rgb> {
    let key: String = name
        .trim()
        .chars()
        .filter(|c| !matches!(c, ' ' | '_' | '-'))
        .flat_map(char::to_lowercase)
        .collect();
    NAMES
        .iter()
        .find(|(n, _)| *n == key)
        .map(|&(_, [r, g, b])| Rgb::new(r, g, b))
}

/// The named colors: the standard web/X11 names.
///
/// Where the old Tk/X11 palette (used by earlier versions of this program) and
/// CSS disagree (green, gray/grey, maroon, purple), the Tk/X11 value is used,
/// so existing drawings keep their colors.
pub const NAMES: &[(&str, [u8; 3])] = &[
    ("aliceblue", [240, 248, 255]),
    ("antiquewhite", [250, 235, 215]),
    ("aqua", [0, 255, 255]),
    ("aquamarine", [127, 255, 212]),
    ("azure", [240, 255, 255]),
    ("beige", [245, 245, 220]),
    ("bisque", [255, 228, 196]),
    ("black", [0, 0, 0]),
    ("blanchedalmond", [255, 235, 205]),
    ("blue", [0, 0, 255]),
    ("blueviolet", [138, 43, 226]),
    ("brown", [165, 42, 42]),
    ("burlywood", [222, 184, 135]),
    ("cadetblue", [95, 158, 160]),
    ("chartreuse", [127, 255, 0]),
    ("chocolate", [210, 105, 30]),
    ("coral", [255, 127, 80]),
    ("cornflowerblue", [100, 149, 237]),
    ("cornsilk", [255, 248, 220]),
    ("crimson", [220, 20, 60]),
    ("cyan", [0, 255, 255]),
    ("darkblue", [0, 0, 139]),
    ("darkcyan", [0, 139, 139]),
    ("darkgoldenrod", [184, 134, 11]),
    ("darkgray", [169, 169, 169]),
    ("darkgreen", [0, 100, 0]),
    ("darkgrey", [169, 169, 169]),
    ("darkkhaki", [189, 183, 107]),
    ("darkmagenta", [139, 0, 139]),
    ("darkolivegreen", [85, 107, 47]),
    ("darkorange", [255, 140, 0]),
    ("darkorchid", [153, 50, 204]),
    ("darkred", [139, 0, 0]),
    ("darksalmon", [233, 150, 122]),
    ("darkseagreen", [143, 188, 143]),
    ("darkslateblue", [72, 61, 139]),
    ("darkslategray", [47, 79, 79]),
    ("darkslategrey", [47, 79, 79]),
    ("darkturquoise", [0, 206, 209]),
    ("darkviolet", [148, 0, 211]),
    ("deeppink", [255, 20, 147]),
    ("deepskyblue", [0, 191, 255]),
    ("dimgray", [105, 105, 105]),
    ("dimgrey", [105, 105, 105]),
    ("dodgerblue", [30, 144, 255]),
    ("firebrick", [178, 34, 34]),
    ("floralwhite", [255, 250, 240]),
    ("forestgreen", [34, 139, 34]),
    ("fuchsia", [255, 0, 255]),
    ("gainsboro", [220, 220, 220]),
    ("ghostwhite", [248, 248, 255]),
    ("gold", [255, 215, 0]),
    ("goldenrod", [218, 165, 32]),
    ("gray", [190, 190, 190]), // Tk/X11 (CSS: 128)
    ("green", [0, 255, 0]),    // Tk/X11 (CSS: 0,128,0)
    ("greenyellow", [173, 255, 47]),
    ("grey", [190, 190, 190]), // Tk/X11 (CSS: 128)
    ("honeydew", [240, 255, 240]),
    ("hotpink", [255, 105, 180]),
    ("indianred", [205, 92, 92]),
    ("indigo", [75, 0, 130]),
    ("ivory", [255, 255, 240]),
    ("khaki", [240, 230, 140]),
    ("lavender", [230, 230, 250]),
    ("lavenderblush", [255, 240, 245]),
    ("lawngreen", [124, 252, 0]),
    ("lemonchiffon", [255, 250, 205]),
    ("lightblue", [173, 216, 230]),
    ("lightcoral", [240, 128, 128]),
    ("lightcyan", [224, 255, 255]),
    ("lightgoldenrodyellow", [250, 250, 210]),
    ("lightgray", [211, 211, 211]),
    ("lightgreen", [144, 238, 144]),
    ("lightgrey", [211, 211, 211]),
    ("lightpink", [255, 182, 193]),
    ("lightsalmon", [255, 160, 122]),
    ("lightseagreen", [32, 178, 170]),
    ("lightskyblue", [135, 206, 250]),
    ("lightslategray", [119, 136, 153]),
    ("lightslategrey", [119, 136, 153]),
    ("lightsteelblue", [176, 196, 222]),
    ("lightyellow", [255, 255, 224]),
    ("lime", [0, 255, 0]),
    ("limegreen", [50, 205, 50]),
    ("linen", [250, 240, 230]),
    ("magenta", [255, 0, 255]),
    ("maroon", [176, 48, 96]), // Tk/X11 (CSS: 128,0,0)
    ("mediumaquamarine", [102, 205, 170]),
    ("mediumblue", [0, 0, 205]),
    ("mediumorchid", [186, 85, 211]),
    ("mediumpurple", [147, 112, 219]),
    ("mediumseagreen", [60, 179, 113]),
    ("mediumslateblue", [123, 104, 238]),
    ("mediumspringgreen", [0, 250, 154]),
    ("mediumturquoise", [72, 209, 204]),
    ("mediumvioletred", [199, 21, 133]),
    ("midnightblue", [25, 25, 112]),
    ("mintcream", [245, 255, 250]),
    ("mistyrose", [255, 228, 225]),
    ("moccasin", [255, 228, 181]),
    ("navajowhite", [255, 222, 173]),
    ("navy", [0, 0, 128]),
    ("oldlace", [253, 245, 230]),
    ("olive", [128, 128, 0]),
    ("olivedrab", [107, 142, 35]),
    ("orange", [255, 165, 0]),
    ("orangered", [255, 69, 0]),
    ("orchid", [218, 112, 214]),
    ("palegoldenrod", [238, 232, 170]),
    ("palegreen", [152, 251, 152]),
    ("paleturquoise", [175, 238, 238]),
    ("palevioletred", [219, 112, 147]),
    ("papayawhip", [255, 239, 213]),
    ("peachpuff", [255, 218, 185]),
    ("peru", [205, 133, 63]),
    ("pink", [255, 192, 203]),
    ("plum", [221, 160, 221]),
    ("powderblue", [176, 224, 230]),
    ("purple", [160, 32, 240]), // Tk/X11 (CSS: 128,0,128)
    ("rebeccapurple", [102, 51, 153]),
    ("red", [255, 0, 0]),
    ("rosybrown", [188, 143, 143]),
    ("royalblue", [65, 105, 225]),
    ("saddlebrown", [139, 69, 19]),
    ("salmon", [250, 128, 114]),
    ("sandybrown", [244, 164, 96]),
    ("seagreen", [46, 139, 87]),
    ("seashell", [255, 245, 238]),
    ("sienna", [160, 82, 45]),
    ("silver", [192, 192, 192]),
    ("skyblue", [135, 206, 235]),
    ("slateblue", [106, 90, 205]),
    ("slategray", [112, 128, 144]),
    ("slategrey", [112, 128, 144]),
    ("snow", [255, 250, 250]),
    ("springgreen", [0, 255, 127]),
    ("steelblue", [70, 130, 180]),
    ("tan", [210, 180, 140]),
    ("teal", [0, 128, 128]),
    ("thistle", [216, 191, 216]),
    ("tomato", [255, 99, 71]),
    ("turquoise", [64, 224, 208]),
    ("violet", [238, 130, 238]),
    ("wheat", [245, 222, 179]),
    ("white", [255, 255, 255]),
    ("whitesmoke", [245, 245, 245]),
    ("yellow", [255, 255, 0]),
    ("yellowgreen", [154, 205, 50]),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_names() {
        assert_eq!(from_name("red"), Some(Rgb::new(255, 0, 0)));
        assert_eq!(from_name("blue"), Some(Rgb::new(0, 0, 255)));
        assert_eq!(from_name("green"), Some(Rgb::new(0, 255, 0)));
        assert_eq!(from_name("orange"), Some(Rgb::new(255, 165, 0)));
        assert_eq!(from_name("black"), Some(Rgb::BLACK));
        assert_eq!(from_name("white"), Some(Rgb::WHITE));
    }

    #[test]
    fn names_are_forgiving() {
        assert_eq!(from_name("Light Blue"), from_name("lightblue"));
        assert_eq!(from_name("DARK_GRAY"), from_name("darkgray"));
        assert_eq!(from_name("  Red "), from_name("red"));
        assert_eq!(from_name("nonsense"), None);
    }

    #[test]
    fn hex_codes_are_not_color_names() {
        assert_eq!(from_name("#3366ff"), None);
        assert_eq!(from_name("#fa0"), None);
    }

    #[test]
    fn channels() {
        assert_eq!(
            from_channels(100.0, 234.0, 17.0),
            Ok(Rgb::new(100, 234, 17))
        );
        assert_eq!(from_channels(0.0, 255.0, 127.6), Ok(Rgb::new(0, 255, 128)));
        assert!(from_channels(256.0, 0.0, 0.0).is_err());
        assert!(from_channels(0.0, -1.0, 0.0).is_err());
        assert!(from_channels(0.0, 0.0, f64::NAN).is_err());
    }

    #[test]
    fn names_table_is_lowercase_and_unique() {
        let mut seen = std::collections::HashSet::new();
        for (n, _) in NAMES {
            assert_eq!(*n, n.to_lowercase());
            assert!(seen.insert(*n), "duplicate color name {n}");
        }
    }

    #[test]
    fn hex_output_for_svg_files() {
        assert_eq!(Rgb::new(1, 171, 255).to_hex(), "#01abff");
    }
}
