//! Files that would take forever, or end the program.

use super::super::limits;
use super::*;

fn error(content: &str) -> String {
    let error = read(&format!("{START}{content}</svg>")).err();
    let error = error.expect("it is too much");
    error.trim_start_matches("can't decode a.svg: ").to_string()
}

const TOO_MANY: &str =
    "it draws more than a million elements, if those count again that are used several times";

/// Elements that each refer to the one before, twice.
fn doubled(element: impl Fn(usize) -> String) -> String {
    (1..=24).map(element).collect()
}

#[test]
fn a_small_file_cannot_draw_millions_of_elements() {
    let shape = "<path id=\"a0\" d=\"M0 0H9V9Z\"/>";
    let uses = doubled(|n| {
        let link = format!("<use href=\"#a{}\"/>", n - 1);
        format!("<g id=\"a{n}\">{link}{link}</g>")
    });
    assert_eq!(error(&format!("{shape}{uses}")), TOO_MANY);

    let patterns = doubled(|n| {
        let shape = format!("<rect width=\"4\" height=\"4\" fill=\"url(#a{})\"/>", n - 1);
        format!("<pattern id=\"a{n}\" width=\"1\" height=\"1\">{shape}{shape}</pattern>")
    });
    let last = "<rect width=\"9\" height=\"9\" fill=\"url(#a24)\"/>";
    assert_eq!(error(&format!("{patterns}{last}")), TOO_MANY);

    let markers = doubled(|n| {
        let marker = format!("<path d=\"M0 0H9\" marker-start=\"url(#a{0})\"/>", n - 1);
        format!("<marker id=\"a{n}\">{marker}{marker}</marker>")
    });
    let last = "<path d=\"M0 0H9\" marker-end=\"url(#a24)\"/>";
    assert_eq!(error(&format!("{markers}{last}")), TOO_MANY);
    // Without the last one, nothing of that is drawn.
    assert!(read(&format!("{START}{markers}</svg>")).is_ok());
}

#[test]
fn a_gradient_is_no_element() {
    let stops = "<stop/>".repeat(12);
    let shapes = "<path d=\"M0 0H1V1Z\" fill=\"url(#a)\"/>".repeat(100_000);
    let text = format!("{START}<linearGradient id=\"a\">{stops}</linearGradient>{shapes}</svg>");
    let document = parse(&text).unwrap();
    assert_eq!(limits::check(&document), Ok(vec![]));
}

#[test]
fn long_chains_do_not_crash() {
    let chain = |count: usize, element: &str| -> String {
        let one = |n: usize| {
            let element = element.replace("NEXT", &format!("a{}", n + 1));
            element.replace("THIS", &format!("a{n}"))
        };
        (0..count).map(one).collect()
    };
    let used = "<path d=\"M0 0H9V9Z\" clip-path=\"url(#a0)\" mask=\"url(#a0)\" fill=\"url(#a0)\" filter=\"url(#a0)\"/>";
    for element in [
        "<clipPath id=\"THIS\" clip-path=\"url(#NEXT)\"><path d=\"M0 0H9V9Z\"/></clipPath>",
        "<mask id=\"THIS\" mask=\"url(#NEXT)\"><path d=\"M0 0H9V9Z\" fill=\"#fff\"/></mask>",
        "<pattern id=\"THIS\" width=\"1\" height=\"1\"><path d=\"M0 0H9V9Z\" fill=\"url(#NEXT)\"/></pattern>",
        "<g id=\"THIS\"><use href=\"#NEXT\"/></g>",
    ] {
        let content = format!("{}{used}", chain(20_000, element));
        assert_eq!(error(&content), TOO_DEEP, "{element}");
    }
    // As long as they may be.
    for (count, element) in [
        (
            1400,
            "<clipPath id=\"THIS\" clip-path=\"url(#NEXT)\"><path d=\"M0 0H9V9Z\"/></clipPath>",
        ),
        (
            1400,
            "<mask id=\"THIS\" mask=\"url(#NEXT)\"><path d=\"M0 0H9V9Z\" fill=\"#fff\"/></mask>",
        ),
        (
            700,
            "<pattern id=\"THIS\" width=\"1\" height=\"1\"><path d=\"M0 0H9V9Z\" fill=\"url(#NEXT)\"/><path d=\"M0 0H1\"/></pattern>",
        ),
        (
            490,
            "<mask id=\"THIS\"><g opacity=\".5\"><path d=\"M0 0H9V9Z\" mask=\"url(#NEXT)\"/></g></mask>",
        ),
    ] {
        read(&format!("{START}{}{used}</svg>", chain(count, element))).unwrap();
    }
    // Two that are short enough on their own. The second one goes on with the first.
    let link = "<clipPath id=\"THIS\" clip-path=\"url(#NEXT)\"><path d=\"M0 0H9V9Z\"/></clipPath>";
    let first = chain(1000, link).replace("#a1000", "#none");
    let second = chain(1000, link)
        .replace("a1000", "A0")
        .replace("\"a", "\"b");
    let second = second.replace("#a", "#b").replace("#A0", "#a0");
    let shapes =
        "<path d=\"M0 0H9\" clip-path=\"url(#a0)\"/><path d=\"M0 0H9\" clip-path=\"url(#b0)\"/>";
    assert_eq!(error(&format!("{first}{second}{shapes}")), TOO_DEEP);
}

#[test]
fn circles_of_references_end() {
    for content in [
        "<pattern id=\"a\" width=\"1\" height=\"1\"><rect width=\"9\" height=\"9\" fill=\"url(#a)\"/></pattern>
        <rect width=\"9\" height=\"9\" fill=\"url(#a)\"/>",
        "<mask id=\"a\" mask=\"url(#a)\"/><rect width=\"9\" height=\"9\" mask=\"url(#a)\"/>",
    ] {
        read(&format!("{START}{content}</svg>")).unwrap();
    }
    assert_eq!(
        error("<g id=\"a\"><use href=\"#b\"/></g><g id=\"b\"><use href=\"#a\"/></g>"),
        "a <use> in it refers to something that contains it"
    );
}

#[test]
fn what_is_never_drawn_is_no_problem() {
    let shape = "<rect width=\"9\" height=\"9\"/>";
    for content in [
        "<defs><text>Hi</text></defs>",
        "<g display=\"none\"><text>Hi</text></g>",
        "<g style=\"display:none\"><text>Hi</text></g>",
        "<symbol id=\"a\"><text>Hi</text></symbol>",
        "<switch><foreignObject requiredExtensions=\"a\"/><g/></switch>",
    ] {
        check_problems(&format!("{content}{shape}"), &[]);
    }
    check_problems(
        &format!("<foreignObject/>{shape}<use href=\"a.svg#b\"/>"),
        &[
            "contains HTML, which isn't drawn",
            "refers to another file (a.svg#b), which isn't drawn; embed it instead",
        ],
    );
}

#[test]
fn huge_numbers_do_not_take_forever() {
    for d in ["M2 3a1 1 0 0 0 1e38 1", "M0 0L1e38 5"] {
        let start = std::time::Instant::now();
        check_problems(
            &format!("<path d=\"{d}\"/>"),
            &["contains a shape that is too large, which isn't drawn"],
        );
        assert!(start.elapsed().as_secs() < 5, "{d}");
    }
}
