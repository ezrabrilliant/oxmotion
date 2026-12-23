//! What usvg doesn't do itself, in `style.rs`.

use super::super::style::applied;
use super::*;

/// Checks the colours of what is drawn, in this order.
#[track_caller]
fn check_colors(content: &str, expected: &[&str]) {
    let drawing = drawing(content);
    assert_eq!(drawing.problems, [""; 0]);
    let list = text(&drawing);
    let colors: Vec<_> = list
        .lines()
        .filter_map(|line| line.split_whitespace().find(|word| word.starts_with('#')))
        .collect();
    assert_eq!(colors, expected, "\n{list}");
}

const BOX: &str = "width=\"9\" height=\"9\"";

#[test]
fn variables_have_the_value_of_the_nearest_element() {
    check_colors(
        &format!(
            "<style>:root {{ --a: red }} .blue {{ --a: blue }} rect {{ fill: var(--a) }}</style>
            <rect {BOX}/>
            <g class=\"blue\"><rect {BOX}/><g style=\"--a: lime\"><rect {BOX}/></g></g>
            <path d=\"M0 0H9V9Z\" fill=\"var(--a)\"/>
            <path d=\"M0 0H9V9Z\" fill=\"var(--b, var(--c, #123456))\"/>"
        ),
        &["#ff0000", "#0000ff", "#00ff00", "#ff0000", "#123456"],
    );
    // Without a value it is as if the declaration weren't there.
    check_colors(
        &format!("<g fill=\"red\"><rect {BOX} style=\"fill:var(--missing)\"/></g>"),
        &["#ff0000"],
    );
}

#[test]
fn rules_count_in_the_usual_order() {
    let sheet = "<style>.a { fill: red } #b { fill: blue } rect { fill: lime !important }</style>";
    check_colors(
        &format!(
            "{sheet}<rect {BOX} class=\"a\" style=\"fill:#111\"/>
            <circle r=\"5\" class=\"a\" fill=\"#222\"/>
            <circle r=\"5\" class=\"a\" id=\"b\"/>
            <circle r=\"5\" class=\"a\" style=\"fill:#333\"/>
            <circle r=\"5\" class=\"a\" style=\"fill:nonsense\"/>"
        )
        .replace("style=\"fill:nonsense\"", ""),
        &["#00ff00", "#ff0000", "#0000ff", "#333333", "#ff0000"],
    );
}

#[test]
fn only_the_text_of_a_style_sheet_counts() {
    check_colors(
        &format!(
            "<style>/* rect {{ fill: red }} */ <!-- rect {{ fill: red !important }} --> <![CDATA[ g > rect {{ fill: blue }} ]]></style>
            <style type=\"text/plain\">rect {{ fill: red }}</style>
            <style media=\"print\">rect {{ fill: red }}</style>
            <g><rect {BOX}/></g>"
        ),
        &["#0000ff"],
    );
}

#[test]
fn colors_of_today() {
    check_colors(
        &format!(
            "<rect {BOX} style=\"fill:rgb(255 0 0 / 50%)\"/>
            <rect {BOX} fill=\"oklch(1 0 0)\"/>
            <rect {BOX} style=\"fill:CurrentColor\"/>
            <g fill=\"red\"><rect {BOX} style=\"fill:initial\"/></g>"
        ),
        &["#ff000080", "#ffffff", "#010203", "#000000"],
    );
    check_problems(
        &format!("<rect {BOX} fill=\"color-mix(in srgb, red, blue)\"/>"),
        &["uses the colour \"color-mix(in srgb, red, blue)\", which isn't one"],
    );
}

#[test]
fn transforms_with_units() {
    let matrix = |css: &str| {
        let list = text(&drawing(&format!(
            "<path d=\"M0 0H9V9Z\" style=\"{css}\"/>"
        )));
        let (_, matrix) = list.split_once("matrix(").unwrap_or_default();
        matrix.split(')').next().unwrap().to_string()
    };
    assert_eq!(matrix("transform:translate(5px, 10%)"), "1 0 0 1 5 10");
    assert_eq!(matrix("translate:5px;scale:2"), "2 0 0 2 5 0");
    assert_eq!(
        matrix("transform:scale(2);transform-origin:center"),
        "2 0 0 2 -50 -50"
    );
    // CSS counts more than the attributes.
    let attributes = "transform=\"scale(var(--a))\" transform-origin=\"50 50\"";
    let content = |origin: &str| {
        let style = format!("--a: 3; transform: scale(2); {origin}");
        text(&drawing(&format!(
            "<path d=\"M0 0H9V9Z\" {attributes} style=\"{style}\"/>"
        )))
    };
    assert!(content("").contains("matrix(2 0 0 2 -50 -50)"));
    assert!(content("transform-origin: 0 0").contains("matrix(2 0 0 2 0 0)"));
    // Without units, this one isn't valid.
    assert!(content("transform-origin: 10 10").contains("matrix(2 0 0 2 -50 -50)"));
    check(
        r##"<style>path { transform: translateX(3px) }</style><path d="M0 0H9V9Z" transform="scale(4)"/>"##,
        "
        fill path(M0 0 L9 0 L9 9 Z)  #000000  matrix(1 0 0 1 3 0)",
    );
}

#[test]
fn sizes_from_css() {
    check(
        r##"<style>rect { width: 1em; height: 4px; x: 2px }</style><rect/><rect width="50"/>"##,
        "
        fill path(M2 0 L18 0 L18 4 L2 4 Z)  #000000
        fill path(M2 0 L18 0 L18 4 L2 4 Z)  #000000",
    );
}

#[test]
fn a_filter_that_is_missing_has_no_effect() {
    check(
        r##"<path d="M0 0H9V9Z" filter="url(#missing)"/>
        <path d="M0 0H9V9Z" style="filter:url(#missing) blur(2px)"/>"##,
        "
        fill path(M0 0 L9 0 L9 9 Z)  #000000
        fill path(M0 0 L9 0 L9 9 Z)  #000000",
    );
}

#[test]
fn values_can_have_quotes() {
    check_colors(
        &format!(
            "<linearGradient id=\"a\"><stop stop-color=\"red\"/></linearGradient>
            <style>rect {{ fill: url(\"#a\"); font-family: \"A &amp; B\" }}</style><rect {BOX}/>"
        ),
        &["#ff0000"],
    );
}

#[test]
fn css_without_effect_is_a_problem() {
    for (style, expected) in [
        (
            "x: calc(1px + 2px)",
            "uses \"x: calc(1px + 2px)\", which has no effect",
        ),
        (
            "clip-path: circle(4px)",
            "uses \"clip-path: circle(4px)\", which has no effect",
        ),
        (
            "vector-effect: non-scaling-stroke",
            "uses vector-effect, which has no effect; some lines may be too wide or too thin",
        ),
        (
            "transform: rotate3d(1, 1, 1, 45deg)",
            "uses a transform in its CSS that oxmotion can't read",
        ),
        (
            "transform: scale(2); transform-origin: center; transform-box: fill-box",
            "uses transform-box, which has no effect; some things may be at the wrong place",
        ),
    ] {
        check_problems(&format!("<rect {BOX} style=\"{style}\"/>"), &[expected]);
    }
    check_problems(
        "<defs><path id=\"a\" d=\"M0 0H9V9Z\" fill=\"var(--a)\"/></defs>
        <use href=\"#a\" style=\"--a: red; --b: red\"/>",
        &["sets the CSS variable --a on a <use>, which has no effect"],
    );
}

#[test]
fn files_without_css_stay_as_they_are() {
    let text =
        format!("{START}<g opacity=\".5\"><path style=\"fill:red\" d=\"M0 0H9\"/></g></svg>");
    let styled = applied(&parse(&text).unwrap()).unwrap();
    assert_eq!((styled.text, styled.problems), (None, vec![]));
}

#[test]
fn elements_of_an_entity_stay_as_they_are() {
    // Their text is only there once, in quotes.
    let file = format!(
        "<!DOCTYPE svg [<!ENTITY a \"<path d='M0 0H9V9Z' style='fill:var(--a, red)'/>\">]>
        {START}<style>path {{ stroke: none }}</style>&a;<path d=\"M0 0H8V8Z\"/>&a;</svg>"
    );
    let list = text(&read(&file).unwrap().colored(Color::BLACK));
    assert!(
        list.contains("fill path(M0 0 L8 0 L8 8 Z)  #000000"),
        "{list}"
    );
}

#[test]
fn selectors_cannot_take_forever() {
    let selector = format!("a {}path", "g ".repeat(24));
    let content = format!(
        "<style>{selector} {{ fill: red }}</style>{}<path/>{}",
        "<g>".repeat(60),
        "</g>".repeat(60)
    );
    assert_eq!(
        read(&format!("{START}{content}</svg>")).err().unwrap(),
        "can't decode a.svg: the selectors in its CSS are too complicated"
    );
}

#[test]
fn css_cannot_fill_the_memory() {
    // Each variable has the one before twice.
    let mut css = String::from("--a0: red;");
    for n in 1..32 {
        css += &format!("--a{n}: var(--a{0}) var(--a{0});", n - 1);
    }
    let file = format!("{START}<g style=\"{css}\"><path fill=\"var(--a31)\"/></g></svg>");
    assert_eq!(
        read(&file).err().expect("it is too much"),
        "can't decode a.svg: its CSS variables refer to each other too often"
    );
    // One that has itself has no value.
    let content =
        format!("<rect {BOX} style=\"--a: var(--b); --b: var(--a); fill: var(--a, red)\"/>");
    drawing(&content);
}
