//! Blurs and shadows. `tests/scenes/svg.tsx` draws the harder ones.

use super::*;

#[test]
fn blurs_and_shadows() {
    // Outside of its region, which is a bit larger than the element, a filter draws nothing.
    check(
        r##"<filter id="a"><feGaussianBlur stdDeviation="2"/></filter>
        <path d="M20 20H30V30Z" filter="url(#a)"/>"##,
        "
        push clip 19 19 12x12
          push blur 2
            fill path(M20 20 L30 20 L30 30 Z)  #000000
          pop
        pop",
    );
    check(
        r##"<filter id="a" x="-1" y="-1" width="3" height="3"><feDropShadow dx="1" dy="2" stdDeviation="2" flood-color="#f00" flood-opacity=".5"/></filter>
        <path d="M20 20H30V30Z" filter="url(#a)"/>"##,
        "
        push drop-shadow 1 2  blur=2  #ff000080
          fill path(M20 20 L30 20 L30 30 Z)  #000000
        pop",
    );
}

/// Shadows as Figma writes them. Each is 4 px lower than the one before.
pub(super) fn figma(shadows: &[&str], content: &str) -> String {
    let hard = "<feColorMatrix in=\"SourceAlpha\" values=\"0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 127 0\" result=\"hard\"/>";
    let mut filter = String::from("<feFlood flood-opacity=\"0\" result=\"below\"/>");
    for (index, color) in shadows.iter().enumerate() {
        let y = 4 * (index + 1);
        filter += &format!(
            "{hard}<feOffset dy=\"{y}\"/><feGaussianBlur stdDeviation=\"2\"/>
            <feComposite in2=\"hard\" operator=\"out\"/><feColorMatrix values=\"{color}\"/>
            <feBlend in2=\"below\" result=\"below\"/>"
        );
    }
    format!(
        "<filter id=\"a\" x=\"0\" y=\"0\" width=\"100\" height=\"100\" filterUnits=\"userSpaceOnUse\"
        color-interpolation-filters=\"sRGB\">{filter}<feBlend in=\"SourceGraphic\" in2=\"below\"/></filter>
        <g filter=\"url(#a)\">{content}</g>"
    )
}

pub(super) const RED: &str = "0 0 0 0 1 0 0 0 0 0 0 0 0 0 0 0 0 0 0.25 0";
const BLUE: &str = "0 0 0 0 0 0 0 0 0 0 0 0 0 0 1 0 0 0 0.5 0";

#[test]
fn shadows_from_figma() {
    check(
        &figma(&[RED], "<path d=\"M20 20H30V30Z\"/>"),
        "
        push drop-shadow 0 4  blur=2  #ff000040
          fill path(M20 20 L30 20 L30 30 Z)  #000000
        pop",
    );
    check(
        &figma(&[RED, BLUE], "<path d=\"M20 20H30V30Z\" fill=\"lime\"/>"),
        "
        push group opacity=0.25
          push blur 2
            fill path(M20 20 L30 20 L30 30 Z)  #ff0000  matrix(1 0 0 1 0 4)
          pop
        pop
        push group opacity=0.5
          push blur 2
            fill path(M20 20 L30 20 L30 30 Z)  #0000ff  matrix(1 0 0 1 0 8)
          pop
        pop
        fill path(M20 20 L30 20 L30 30 Z)  #00ff00",
    );
    // Glass throws the same shadow, but it can't be seen through the glass.
    check(
        &figma(
            &[RED],
            "<path d=\"M20 20H30V30Z\" fill=\"#fff\" fill-opacity=\".2\"/>",
        ),
        "
        push group opacity=0.25
          push blur 2
            fill path(M20 20 L30 20 L30 30 Z)  #ff0000  matrix(1 0 0 1 0 4)
          pop
          push erase
            fill path(M20 20 L30 20 L30 30 Z)  #ffffff
          pop
        pop
        fill path(M20 20 L30 20 L30 30 Z)  #ffffff33",
    );
}

#[test]
fn shadows_in_shadows_cannot_fill_the_memory() {
    let mut content = String::from("<rect width=\"9\" height=\"9\"/>");
    for _ in 0..20 {
        content = figma(&[RED, BLUE], &content);
    }
    let drawing = drawing(&content);
    assert!(drawing.items.len() < 300_000, "{}", drawing.items.len());
}

#[test]
fn filters_that_would_look_wrong_have_no_effect() {
    const PROBLEM: &str =
        "contains a filter that isn't a usual blur or shadow, which has no effect";
    for filter in [
        // It would have to be blurred more in one direction.
        "<feGaussianBlur stdDeviation=\"2 0\"/>",
        // Only a part of it is blurred.
        "<feGaussianBlur stdDeviation=\"2\" width=\"5\"/>",
        // It makes the edges sharp again.
        "<feGaussianBlur stdDeviation=\"2\"/>
        <feColorMatrix values=\"1 0 0 0 0 0 1 0 0 0 0 0 1 0 0 0 0 0 18 0\"/>",
        "<feMorphology operator=\"dilate\" radius=\"2\"/>",
    ] {
        let content =
            format!("<filter id=\"a\">{filter}</filter><path d=\"M0 0H9V9Z\" filter=\"url(#a)\"/>");
        check_problems(&content, &[PROBLEM]);
        assert_eq!(
            text(&drawing(&content)),
            "fill path(M0 0 L9 0 L9 9 Z)  #000000\n"
        );
    }
}

#[test]
fn shadows_of_something_transparent() {
    // There is no way to tell how the shadow of a gradient like this has to look.
    let gradient =
        "<linearGradient id=\"g\"><stop/><stop offset=\"1\" stop-opacity=\"0\"/></linearGradient>";
    let shape = format!("{gradient}<path d=\"M20 20H30V30Z\" fill=\"url(#g)\"/>");
    check_problems(
        &figma(&[RED], &shape),
        &["contains the shadow of something transparent, which may look wrong"],
    );
}
