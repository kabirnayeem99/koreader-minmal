//! What `fbink -e` says about the screen, and whether it is safe to draw on.

use crate::canvas::{HEIGHT, WIDTH};

#[derive(Debug, PartialEq, Eq)]
pub struct Geometry {
    pub stride: u32,
    pub bits: u32,
    pub rotation: u32,
}

/// Accepts only an upright 1072x1448 screen with one grey byte to a pixel.
pub fn parse(text: &str) -> Result<Geometry, String> {
    let value = |name: &str| -> Result<u32, String> {
        text.split([';', '\n'])
            .find_map(|part| part.trim().strip_prefix(name)?.strip_prefix('='))
            .and_then(|v| v.trim_matches('\'').parse().ok())
            .ok_or_else(|| format!("fbink did not report {name}"))
    };
    let (width, height) = (value("screenWidth")?, value("screenHeight")?);
    let geometry = Geometry {
        stride: value("lineLength")?,
        bits: value("BPP")?,
        rotation: value("currentRota")?,
    };
    let expected = (width, height) == (WIDTH, HEIGHT)
        && geometry.bits == 8
        && (WIDTH..=4096).contains(&geometry.stride)
        && geometry.rotation <= 3
        && value("invertedGrayscale")? == 0;
    if expected {
        Ok(geometry)
    } else {
        Err(format!(
            "unexpected screen: {width}x{height}, {} bits, line {}, rotation {}",
            geometry.bits, geometry.stride, geometry.rotation
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PW4: &str = "viewWidth=1072;viewHeight=1448;screenWidth=1072;screenHeight=1448;DPI=300;BPP=8;lineLength=1088;invertedGrayscale=0;FBID='mxc_epdc_fb';currentRota=3;canRotate=1;\n";

    #[test]
    fn only_the_expected_screen_is_drawn_on() {
        assert_eq!(
            parse(PW4),
            Ok(Geometry {
                stride: 1088,
                bits: 8,
                rotation: 3
            })
        );
        for (from, to) in [
            ("screenWidth=1072", "screenWidth=1448"),
            ("BPP=8", "BPP=32"),
            ("lineLength=1088", "lineLength=1000"),
            ("currentRota=3", "currentRota=7"),
            ("invertedGrayscale=0", "invertedGrayscale=1"),
            ("BPP=8", "bpp=8"),
        ] {
            assert!(parse(&PW4.replace(from, to)).is_err(), "{to}");
        }
        assert!(parse("").is_err());
    }
}
