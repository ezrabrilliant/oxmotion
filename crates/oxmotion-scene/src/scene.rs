use oxmotion_core::{DisplayList, ElementTree, Warning};

use crate::layout::layout;
use crate::measure::Answers;
use crate::paint::paint;
use crate::picture::{PictureFiles, PictureReader};
use crate::style::StyleResolver;
use crate::text::TextEngine;
use crate::{FontLibrary, SceneError};

/// Turns element trees into display lists. It keeps fonts, parsed CSS and scratch
/// memory between frames, so each render thread should reuse its own.
pub struct SceneBuilder {
    pub(crate) styles: StyleResolver,
    pub(crate) text: TextEngine,
    pictures: PictureReader,
    pub(crate) answers: Answers,
}

impl SceneBuilder {
    pub fn new(fonts: FontLibrary) -> Self {
        SceneBuilder {
            styles: StyleResolver::default(),
            text: TextEngine::new(fonts),
            pictures: PictureReader::default(),
            answers: Answers::default(),
        }
    }

    /// Says where the files of pictures come from. Without this, a tree with an `<Img>` is an
    /// error.
    #[must_use]
    pub fn with_files(mut self, files: impl PictureFiles + 'static) -> Self {
        self.pictures.set_files(files);
        self
    }

    /// Lays out `tree` in a frame of `width` × `height` pixels. Warnings about styles that
    /// have no effect are added to `warnings` as soon as the styles are read, so they also
    /// survive an error: a warning often explains the error. Warnings about characters are
    /// added only once the whole scene is painted, so an error earlier in the build drops
    /// them.
    pub fn build(
        &mut self,
        tree: &ElementTree,
        width: u32,
        height: u32,
        warnings: &mut Vec<Warning>,
    ) -> Result<DisplayList, SceneError> {
        tree.validate()?;
        let styles = self.styles.resolve_tree(tree, warnings);
        let mut paragraphs = self.text.paragraphs(tree, &styles)?;
        let pictures = self.pictures.pictures(tree, &styles, warnings)?;
        let boxes = layout(tree, &styles, &mut paragraphs, &pictures, width, height);
        let items = paint(tree, &styles, &boxes, &paragraphs, &pictures, warnings);
        Ok(DisplayList {
            width,
            height,
            items,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{test_font, test_font_bytes, test_fonts, tree};
    use parley::fontique::Script;

    /// The display list of JSON nodes in a 200×100 frame, without its first line.
    fn list(nodes: &str) -> String {
        let mut warnings = Vec::new();
        let list = SceneBuilder::new(test_fonts())
            .build(&tree(nodes), 200, 100, &mut warnings)
            .unwrap();
        assert_eq!(warnings, []);
        let text = list.to_text();
        text.strip_prefix("frame 200x100\n").unwrap().to_string()
    }

    /// The display list of one 100×50 `<Box>` at the top left with `style` (JSON).
    fn single(style: &str) -> String {
        list(&format!(
            r#"[{{"kind":"Box","parent":null,"style":{{"alignSelf":"flex-start","width":100,"height":50,{style}}}}}]"#
        ))
    }

    #[test]
    fn a_box_paints_shadows_background_gradients_and_border_in_css_order() {
        assert_eq!(
            single(
                r#""background":"radial-gradient(circle 9px, red, blue), linear-gradient(red, blue), white",
                   "boxShadow":"0 0 4px red, 1px 2px 0 3px blue","border":"2px solid black","borderRadius":8"#
            ),
            "\
shadow -2 -1 106x56 r=11  blur=0  #0000ff  outside 0 0 100x50 r=8
shadow 0 0 100x50 r=8  blur=2  #ff0000  outside 0 0 100x50 r=8
fill 0 0 100x50 r=8  #ffffff
fill 0 0 100x50 r=8  linear(50 2 to 50 48, #ff0000 0, #0000ff 1)
fill 0 0 100x50 r=8  radial(9x9 at 50 25, #ff0000 0, #0000ff 1)
fill ring(0 0 100x50 r=8 minus 2 2 96x46 r=6)  #000000
"
        );
    }

    #[test]
    fn huge_numbers_are_warnings_and_never_reach_text_layout() {
        let mut warnings = Vec::new();
        SceneBuilder::new(test_fonts())
            .build(
                &tree(
                    r#"[
                        {"kind":"Text","parent":null,"style":{"fontFamily":"Test","borderWidth":3e38,"paddingLeft":"2e9px"}},
                        {"kind":"Run","parent":0,"text":"x"}
                    ]"#,
                ),
                200,
                100,
                &mut warnings,
            )
            .unwrap();
        let messages: Vec<&str> = warnings.iter().map(|w| w.message.as_str()).collect();
        assert_eq!(
            messages,
            [
                "<Text> style.paddingLeft: \"2e9px\" is too large, a number can be at most 1000000000 (character 1)",
                "<Text> style.borderWidth: 300000000000000000000000000000000000000 is too large",
            ]
        );
    }

    #[test]
    fn invisible_parts_are_left_out() {
        assert_eq!(single(r#""borderRadius":4"#), "");
        assert_eq!(single(r#""background":"transparent""#), "");
        for hidden in [
            r#""opacity":0"#,
            r#""display":"none""#,
            r#""transform":"scale(0)""#,
        ] {
            assert_eq!(
                list(&format!(
                    r#"[
                        {{"kind":"Box","parent":null,"style":{{{hidden}}}}},
                        {{"kind":"Box","parent":0,"style":{{"width":9,"height":9,"background":"red"}}}},
                        {{"kind":"Box","parent":null,"style":{{"height":9,"background":"blue"}}}}
                    ]"#
                ))
                .lines()
                .count(),
                1,
                "{hidden}"
            );
        }
    }

    #[test]
    fn radii_shrink_to_fit() {
        assert_eq!(
            single(r#""background":"red","borderRadius":999"#),
            "fill 0 0 100x50 r=25  #ff0000\n"
        );
        assert_eq!(
            single(r#""background":"red","borderRadius":"50%""#),
            "fill 0 0 100x50 r=[50/25 50/25 50/25 50/25]  #ff0000\n"
        );
    }

    #[test]
    fn inner_radii_shrink_to_fit_inside_the_border() {
        // 100 minus the border is 96, in a padding box only 92 wide and high.
        let text = list(
            r#"[{"kind":"Box","parent":null,"style":{"alignSelf":"flex-start","width":100,"height":100,
                "border":"4px solid red","borderRadius":"100px 0 0 0","overflow":"hidden"}}]"#,
        );
        let inner = "4 4 92x92 r=[92/92 0/0 0/0 0/0]";
        assert!(text.contains(&format!("minus {inner})")), "{text}");
        assert!(text.contains(&format!("push clip {inner}")), "{text}");
    }

    #[test]
    fn borders_of_one_colour_are_a_single_ring() {
        assert_eq!(
            single(r#""borderBottom":"3px solid red""#),
            "fill ring(0 0 100x50 minus 0 0 100x47)  #ff0000\n"
        );
    }

    #[test]
    fn borders_of_different_colours_are_split_at_the_corners() {
        assert_eq!(
            single(r#""borderTop":"10px solid red","borderLeft":"10px solid blue""#),
            "\
push clip polygon(0 0, 100 0, 100 50, 0 50, 10 50, 55 30, 10 10)
  fill ring(0 0 100x50 minus 10 10 90x40)  #ff0000
pop
push clip polygon(0 50, 0 0, 10 10, 55 30, 10 50)
  fill ring(0 0 100x50 minus 10 10 90x40)  #0000ff
pop
"
        );
    }

    #[test]
    fn a_small_radius_grows_less_than_the_shadow_spread() {
        let shadow = |radius: &str| {
            single(&format!(
                r#""boxShadow":"0 0 0 20px red","borderRadius":{radius}"#
            ))
        };
        // 20 * (1 - (1 - r/20)^3) is added to the radius.
        for (radius, grown) in [("2", "7.42"), ("8", "23.68"), ("20", "40"), ("30", "45")] {
            let text = shadow(radius);
            // The shadow's radius, not that of the box it cuts out.
            assert!(
                text.contains(&format!("140x90 r={grown} ")),
                "{radius}: {text}"
            );
        }
        assert!(!shadow("0").contains(" r="), "{}", shadow("0"));
        let nearly_sharp = shadow("0.01");
        assert!(nearly_sharp.contains("140x90 r=0.04 "), "{nearly_sharp}");
    }

    #[test]
    fn the_corners_of_a_smaller_shadow_fit_into_it() {
        let text = single(r#""boxShadow":"0 0 20px -20px red","borderRadius":"50px 0 0 0""#);
        // The radius is 30 before that, but the shadow is only 10 high.
        assert!(text.contains("60x10 r=[10/10 0/0 0/0 0/0] "), "{text}");
    }

    #[test]
    fn a_thin_border_at_a_fractional_position_has_all_four_sides() {
        assert_eq!(
            list(
                r#"[{"kind":"Box","parent":null,"style":{
                    "position":"absolute","left":10.25,"top":10.25,"width":20,"height":20,
                    "border":"0.5px solid red"}}]"#
            ),
            "fill ring(10 10 20x20 minus 11 11 18x18)  #ff0000\n"
        );
    }

    #[test]
    fn a_gradient_needs_a_padding_box() {
        assert_eq!(
            single(r#""background":"linear-gradient(red, blue)","borderWidth":"25px 0""#),
            "fill ring(0 0 100x50 minus 0 25 100x0)  #000000\n"
        );
    }

    #[test]
    fn corner_lines_of_unequal_borders_stop_at_their_corner() {
        let sides = r#""borderTop":"2px solid red","borderLeft":"20px solid blue""#;
        let clips = |style: &str| -> Vec<String> {
            single(style)
                .lines()
                .filter(|line| line.starts_with("push clip"))
                .map(str::to_string)
                .collect()
        };
        // The sides without a border go to the top, which comes before them.
        assert_eq!(
            clips(sides),
            [
                "push clip polygon(0 0, 100 0, 100 50, 0 50, 20 50, 60 26, 20 2)",
                "push clip polygon(0 50, 0 0, 20 2, 60 26, 20 50)",
            ]
        );
        // The whole top-right arc belongs to the top.
        assert_eq!(
            clips(&format!(r#"{sides},"borderRadius":25"#)),
            [
                "push clip polygon(0 0, 100 0, 100 50, 0 50, 25 50, 60 26, 25 2.5)",
                "push clip polygon(0 50, 0 0, 25 2.5, 60 26, 25 50)",
            ]
        );
        // A transparent side keeps its part of the ring empty.
        assert_eq!(
            clips(&format!(
                r#"{sides},"borderRight":"10px solid transparent""#
            )),
            [
                "push clip polygon(0 0, 100 0, 90 2, 55 26, 20 2)",
                "push clip polygon(0 50, 0 0, 20 2, 55 26, 20 50)",
            ]
        );
    }

    #[test]
    fn effects_wrap_the_element_and_its_children() {
        assert_eq!(
            list(
                r#"[
                    {"kind":"Box","parent":null,"style":{
                        "height":40,"background":"red","borderRadius":4,"border":"1px solid blue","overflow":"hidden",
                        "opacity":0.5,"mixBlendMode":"screen","filter":"blur(2px) drop-shadow(1px 1px 4px black)"}},
                    {"kind":"Box","parent":0,"style":{"flex":1,"background":"lime"}},
                    {"kind":"Box","parent":null,"style":{"height":10,"background":"white"}}
                ]"#
            ),
            "\
push group opacity=0.5 blend=Screen
  push drop-shadow 1 1  blur=4  #000000
    push blur 2
      fill 0 0 200x40 r=4  #ff0000
      fill ring(0 0 200x40 r=4 minus 1 1 198x38 r=3)  #0000ff
      push clip 1 1 198x38 r=3
        fill 1 1 198x38  #00ff00
      pop
    pop
  pop
pop
fill 0 40 200x10  #ffffff
"
        );
    }

    #[test]
    fn a_backdrop_is_behind_the_element_and_only_fades_and_clips_with_it() {
        let glass = |style: &str| {
            list(&format!(
                r##"[{{"kind":"Box","parent":null,"style":{{"height":40,"background":"#ffffff40","borderRadius":4,{style}}}}}]"##
            ))
        };
        assert_eq!(
            glass(r#""backdropFilter":"blur(12px)""#),
            "\
backdrop 0 0 200x40 r=4  blur=12
fill 0 0 200x40 r=4  #ffffff40
"
        );
        assert_eq!(
            glass(
                r#""backdropFilter":"blur(3px) blur(4px)","opacity":0.5,"clipPath":"inset(5px)","filter":"blur(2px)","boxShadow":"0 2px 6px black""#
            ),
            "\
push group opacity=0.5
  push clip 5 5 190x30
    backdrop 0 0 200x40 r=4  blur=5  own-layers=2
    push blur 2
      shadow 0 2 200x40 r=4  blur=3  #000000  outside 0 0 200x40 r=4
      fill 0 0 200x40 r=4  #ffffff40
    pop
  pop
pop
"
        );
        let plain = "fill 0 0 200x40 r=4  #ffffff40\n";
        assert_eq!(glass(r#""backdropFilter":"none""#), plain);
        assert_eq!(glass(r#""backdropFilter":"blur(0)""#), plain);
    }

    #[test]
    fn hidden_elements_and_spans_leave_the_layers_around_them_open() {
        let text = list(
            r#"[
                {"kind":"Box","parent":null,"style":{"opacity":0.5,"flexDirection":"column"}},
                {"kind":"Box","parent":0,"style":{"display":"none"}},
                {"kind":"Box","parent":1},
                {"kind":"Text","parent":0,"style":{"fontFamily":"Test"}},
                {"kind":"Span","parent":3},
                {"kind":"Run","parent":4,"text":"x"},
                {"kind":"Box","parent":0,"style":{"height":9,"background":"red"}}
            ]"#,
        );
        assert_eq!(
            text,
            "\
push group opacity=0.5
  text \"x\"  x=0 y=16  size=16  #000000
  fill 0 20 200x9  #ff0000
pop
"
        );
    }

    #[test]
    fn transforms_nest_and_isolate_blend_modes() {
        let nodes = |blend: &str| {
            list(&format!(
                r#"[
                    {{"kind":"Box","parent":null,"style":{{"width":100,"height":100,"transform":"translateX(10px) scale(2)","transformOrigin":"0 0"}}}},
                    {{"kind":"Box","parent":0,"style":{{"width":50,"height":50,"background":"red","transform":"translateX(100%)"{blend}}}}}
                ]"#
            ))
        };
        assert_eq!(
            nodes(""),
            "fill 0 0 50x50  #ff0000  matrix(2 0 0 2 110 0)\n"
        );
        assert_eq!(
            nodes(r#","mixBlendMode":"multiply""#),
            "\
push group  matrix(2 0 0 2 10 0)
  push group blend=Multiply  matrix(2 0 0 2 110 0)
    fill 0 0 50x50  #ff0000  matrix(2 0 0 2 110 0)
  pop
pop
"
        );
    }

    #[test]
    fn text_is_drawn_inside_padding_and_border() {
        let text = list(
            r##"[
                {"kind":"Text","parent":null,"style":{"fontFamily":"Test","fontSize":20,"padding":"5px 7px",
                    "border":"1px solid red","background":"#eee","color":"#123"}},
                {"kind":"Run","parent":0,"text":"Hi "},
                {"kind":"Span","parent":0,"style":{"color":"blue"}},
                {"kind":"Run","parent":2,"text":"you"}
            ]"##,
        );
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[0], "fill 0 0 200x37  #eeeeee");
        // 1 border + 5 padding + 20 down to the baseline.
        assert_eq!(lines[2], "text \"Hi \"  x=8 y=26  size=20  #112233");
        assert!(lines[3].starts_with("text \"you\"  x="), "{}", lines[3]);
        assert!(lines[3].ends_with("y=26  size=20  #0000ff"), "{}", lines[3]);
    }

    #[test]
    fn missing_glyphs_are_warnings() {
        let nodes = r#"[
            {"kind":"Text","parent":null,"style":{"fontFamily":"Test"},"source":{"file":"src/A.tsx","line":3,"column":7}},
            {"kind":"Run","parent":0,"text":"漢"}
        ]"#;
        let mut warnings = Vec::new();
        SceneBuilder::new(test_fonts())
            .build(&tree(nodes), 200, 100, &mut warnings)
            .unwrap();
        assert_eq!(
            warnings[0].message,
            "<Text>: no font that was tried has a glyph for \"漢\"; add a font that has it to fontFamily"
        );
        assert_eq!(warnings[0].source.as_ref().unwrap().line, 3);
    }

    #[test]
    fn borrowed_characters_are_warnings_with_a_group_per_list() {
        let mut fonts = test_fonts();
        fonts
            .register(&test_font("Other Font"), test_font_bytes())
            .unwrap();
        // Quicksand has no Cyrillic, so Inter draws it for both lists.
        let inter = fonts.context.collection.family_id("Inter").unwrap();
        fonts
            .context
            .collection
            .append_fallbacks(Script::from_bytes(*b"Cyrl"), std::iter::once(inter));
        let nodes = r#"[
            {"kind":"Text","parent":null,"style":{"fontFamily":"Test"}},
            {"kind":"Span","parent":0,"style":{"fontFamily":"Test"}},
            {"kind":"Run","parent":1,"text":"Жд"},
            {"kind":"Span","parent":0,"style":{"fontFamily":"Other Font"}},
            {"kind":"Run","parent":3,"text":"Ж"}
        ]"#;
        let mut warnings = Vec::new();
        SceneBuilder::new(fonts)
            .build(&tree(nodes), 200, 100, &mut warnings)
            .unwrap();
        let shown: Vec<(&str, Option<&str>)> = warnings
            .iter()
            .map(|w| (w.message.as_str(), w.group.as_deref()))
            .collect();
        assert_eq!(
            shown,
            [
                (
                    "<Text>: \"Жд\" isn't in the font \"Test\", so this machine's \"Inter\" draws it. It can look different on another machine; add a font that has it to fontFamily",
                    Some("characters from Inter for fontFamily Test"),
                ),
                (
                    "<Text>: \"Ж\" isn't in the font \"Other Font\", so this machine's \"Inter\" draws it. It can look different on another machine; add a font that has it to fontFamily",
                    Some("characters from Inter for fontFamily Other Font"),
                ),
            ]
        );
    }

    #[test]
    fn warnings_come_out_even_when_the_frame_fails() {
        let nodes = r#"[
            {"kind":"Text","parent":null,"style":{"fontfamily":"Test","fontFamily":"Tset"}},
            {"kind":"Run","parent":0,"text":"x"}
        ]"#;
        let mut warnings = Vec::new();
        let error = SceneBuilder::new(test_fonts())
            .build(&tree(nodes), 200, 100, &mut warnings)
            .unwrap_err();
        assert!(error.to_string().contains("\"Tset\""), "{error}");
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].group.as_deref(), Some("style.fontfamily"));
    }

    #[test]
    fn a_builder_gives_the_same_scene_every_time() {
        let nodes = tree(
            r#"[
                {"kind":"Text","parent":null,"style":{"fontFamily":"Test","transform":"rotate(3deg)"}},
                {"kind":"Run","parent":0,"text":"again"}
            ]"#,
        );
        let mut builder = SceneBuilder::new(test_fonts());
        let mut build = || builder.build(&nodes, 200, 100, &mut Vec::new()).unwrap();
        let first = build();
        assert_eq!(build(), first);
    }
}
