//! Masks and clip paths. `tests/scenes/svg.tsx` draws the harder ones.

use super::*;

#[test]
fn clips() {
    check(
        r##"<clipPath id="a"><path d="M0 0H5V5Z"/></clipPath>
        <clipPath id="all"><rect width="100" height="100"/></clipPath>
        <clipPath id="elsewhere"><rect x="50" width="50" height="50"/></clipPath>
        <rect width="10" height="10" clip-path="url(#a)"/>
        <rect width="20" height="10" clip-path="url(#all)"/>
        <rect width="30" height="10" clip-path="url(#elsewhere)"/>"##,
        "
        push clip path(M0 0 L5 0 L5 5 Z)
          fill path(M0 0 L10 0 L10 10 L0 10 Z)  #000000
        pop
        fill path(M0 0 L20 0 L20 10 L0 10 Z)  #000000",
    );
}

#[test]
fn several_shapes_in_a_clip() {
    // They go around in different directions, so one of them has to be turned.
    check(
        r##"<clipPath id="a"><path d="M0 0H5V5Z"/><path d="M0 0V5H5Z"/></clipPath>
        <path d="M0 0H10V10Z" clip-path="url(#a)"/>"##,
        "
        push clip path(M0 0 L5 0 L5 5 Z M5 5 L0 5 L0 0 Z)
          fill path(M0 0 L10 0 L10 10 Z)  #000000
        pop",
    );
    // The left half of this one goes around in the other direction than its right half.
    let content =
        "<clipPath id=\"a\"><path d=\"M0 0L9 9V0L0 9Z\"/><path d=\"M1 4H8V5H1Z\"/></clipPath>
        <path d=\"M0 0H10V10Z\" clip-path=\"url(#a)\"/>";
    assert!(text(&drawing(content)).contains("push mask"));
    // This one has a hole, whatever the other one does.
    check(
        r##"<clipPath id="a"><path clip-rule="evenodd" d="M0 0H5V5Z M1 1H3V3Z"/><path d="M1 0H2V5Z"/></clipPath>
        <path d="M0 0H10V10Z" clip-path="url(#a)"/>"##,
        "
        push group
          fill path(M0 0 L10 0 L10 10 Z)  #000000
          push mask
            fill evenodd path(M0 0 L5 0 L5 5 Z M1 1 L3 1 L3 3 Z)  #ffffff
            fill path(M1 0 L2 0 L2 5 Z)  #ffffff
          pop
        pop",
    );
}

#[test]
fn a_mask_with_one_white_shape_is_a_clip() {
    check(
        r##"<mask id="a"><rect width="5" height="5" fill="#fff"/></mask>
        <rect width="10" height="10" mask="url(#a)"/>"##,
        "
        push clip path(M0 0 L5 0 L5 5 L0 5 Z)
          fill path(M0 0 L10 0 L10 10 L0 10 Z)  #000000
        pop",
    );
}

#[test]
fn the_brightness_of_a_mask_counts() {
    // Black hides, and what is as bright as #808080 lets half through.
    check(
        r##"<mask id="a"><path d="M0 0H9V9Z" fill="#fff"/><path d="M0 0H4V4Z"/><path d="M0 0H2V2Z" fill="#808080"/></mask>
        <rect width="10" height="10" mask="url(#a)"/>"##,
        "
        push group
          fill path(M0 0 L10 0 L10 10 L0 10 Z)  #000000
          push mask
            fill path(M0 0 L9 0 L9 9 Z)  #ffffff
            push erase
              fill path(M0 0 L4 0 L4 4 Z)  #000000
            pop
            push erase
              fill path(M0 0 L2 0 L2 2 Z)  #808080
            pop
            fill path(M0 0 L2 0 L2 2 Z)  #ffffff80
          pop
        pop",
    );
    check(
        r##"<linearGradient id="g"><stop stop-color="#fff"/><stop offset="1"/></linearGradient>
        <mask id="a"><rect width="10" height="10" fill="url(#g)"/></mask>
        <rect width="10" height="10" mask="url(#a)"/>"##,
        "
        push group
          fill path(M0 0 L10 0 L10 10 L0 10 Z)  #000000
          push mask
            fill path(M0 0 L10 0 L10 10 L0 10 Z)  linear(0 0 to 10 0, #ffffff 0, #ffffff00 1)
          pop
        pop",
    );
    // A black mask hides everything.
    check(
        r##"<mask id="a"><rect width="10" height="10"/></mask><rect width="10" height="10" mask="url(#a)"/>"##,
        "",
    );
}

#[test]
fn black_in_a_clip_hides_only_what_is_in_the_clip() {
    check(
        r##"<clipPath id="c"><path d="M2 2H4V4Z"/></clipPath>
        <mask id="a"><path d="M0 0H9V9Z" fill="#fff"/><g clip-path="url(#c)"><path d="M0 0H8V8Z"/></g></mask>
        <path d="M0 0H10V10Z" mask="url(#a)"/>"##,
        "
        push group
          fill path(M0 0 L10 0 L10 10 Z)  #000000
          push mask
            fill path(M0 0 L9 0 L9 9 Z)  #ffffff
            push clip path(M2 2 L4 2 L4 4 Z)
              push erase
                push clip path(M2 2 L4 2 L4 4 Z)
                  fill path(M0 0 L8 0 L8 8 Z)  #000000
                pop
              pop
            pop
          pop
        pop",
    );
}

#[test]
fn the_opacity_of_an_alpha_mask_counts() {
    check(
        r##"<mask id="a" style="mask-type:alpha"><rect width="10" height="10" opacity=".5"/></mask>
        <g mask="url(#a)" opacity=".25"><rect width="10" height="10"/></g>"##,
        "
        push group opacity=0.25
          fill path(M0 0 L10 0 L10 10 L0 10 Z)  #000000
          push mask
            fill path(M0 0 L10 0 L10 10 L0 10 Z)  #00000080
          pop
        pop",
    );
}

#[test]
fn a_mask_ends_at_the_edge_of_its_region() {
    check(
        r##"<mask id="a" maskUnits="userSpaceOnUse" x="0" y="0" width="5" height="5"><path d="M0 0H9V9Z" fill="#fff"/></mask>
        <path d="M0 0H10V10Z" mask="url(#a)"/>"##,
        "
        push clip path(M0 0 L9 0 L9 9 Z)
          push clip path(M0 0 L5 0 L5 5 L0 5 Z)
            fill path(M0 0 L10 0 L10 10 Z)  #000000
          pop
        pop",
    );
}

#[test]
fn what_a_mask_cannot_have() {
    let shape = "<rect width=\"10\" height=\"10\" mask=\"url(#a)\"/>";
    let white = "<rect width=\"10\" height=\"10\" fill=\"#fff\"";
    for content in [
        format!("{white}/>{white} style=\"mix-blend-mode:difference\"/>"),
        format!("{white} style=\"filter:drop-shadow(2px 2px 0 #000)\"/>"),
    ] {
        check_problems(
            &format!("<mask id=\"a\">{content}</mask>{shape}"),
            &["contains a complicated mask, which has no effect"],
        );
    }
}
