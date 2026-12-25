use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::Arc;

use oxmotion_core::{Color, ElementKind, ElementTree, FontData, Glyph, GlyphRun, Point};
use parley::setting::Tag;
use parley::{
    Alignment, AlignmentOptions, FontFamily, FontVariation, FontVariations, FontWeight,
    LayoutContext, PositionedLayoutItem, TextWrapMode, WhiteSpaceCollapse,
};
use taffy::{AvailableSpace, Size};

use unicode_properties::UnicodeEmoji;
use unicode_segmentation::UnicodeSegmentation;

use crate::fonts::{DEFAULT_FAMILY, font_style};
use crate::style::{LineHeight, Style, TextAlign, TextStyle, WhiteSpace};
use crate::{FontLibrary, SceneError};

/// What parley carries along with each piece of text.
#[derive(Debug, Clone, PartialEq)]
struct TextBrush {
    color: Color,
    /// The `fontFamily` list as written.
    family: Arc<str>,
}

impl Default for TextBrush {
    fn default() -> Self {
        TextBrush {
            color: Color::BLACK,
            family: Arc::from(""),
        }
    }
}

/// Shapes `<Text>` elements.
pub(crate) struct TextEngine {
    fonts: FontLibrary,
    layouts: LayoutContext<TextBrush>,
    /// `fontFamily` lists that were already found to be fine.
    checked: HashSet<Arc<str>>,
    /// For each `fontFamily` list and font (its blob id and index): `None` when the list
    /// names the font, otherwise the name of the font that lends it characters.
    lenders: HashMap<(Arc<str>, u64, u32), Option<Arc<str>>>,
}

/// The shaped text of one `<Text>`. It can be broken into lines again for each width
/// layout tries.
pub(crate) struct Paragraph {
    layout: parley::Layout<TextBrush>,
    /// The text after white space was collapsed; glyph positions refer to it.
    text: String,
    /// The characters that no font that was tried has a glyph for.
    pub(crate) missing: String,
    /// The characters that come from a font `fontFamily` doesn't name.
    pub(crate) borrowed: Vec<Borrowed>,
    pub(crate) monochrome_emoji: bool,
}

/// Characters the named fonts don't have, drawn with another font of this machine.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Borrowed {
    characters: String,
    /// The `fontFamily` list that doesn't name the font.
    pub(crate) family: Arc<str>,
    /// The name of the font that draws them.
    pub(crate) font: Arc<str>,
}

impl fmt::Display for Borrowed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Borrowed {
            characters,
            family,
            font,
        } = self;
        let characters = quoted(characters);
        if characters.contains('\u{fe0f}') {
            return write!(
                f,
                "{characters} uses this machine's \"{font}\" for emoji. It can look different on another machine"
            );
        }
        write!(
            f,
            "{characters} isn't in the font \"{family}\", so this machine's \"{font}\" draws it. It can look different on another machine; add a font that has it to fontFamily"
        )
    }
}

/// `text` between double quotes, for a message. Only control characters are escaped:
/// `{:?}` would also escape the marks and joiners that words and emoji are made of.
pub(crate) fn quoted(text: &str) -> String {
    let mut quoted = String::from('"');
    for c in text.chars() {
        if c.is_control() {
            quoted.extend(c.escape_default());
        } else {
            quoted.push(c);
        }
    }
    quoted.push('"');
    quoted
}

impl TextEngine {
    pub(crate) fn new(fonts: FontLibrary) -> Self {
        TextEngine {
            fonts,
            layouts: LayoutContext::new(),
            checked: HashSet::new(),
            lenders: HashMap::new(),
        }
    }

    /// Shapes every `<Text>` of the tree. `styles` and the result have one entry per node.
    pub(crate) fn paragraphs(
        &mut self,
        tree: &ElementTree,
        styles: &[Style],
    ) -> Result<Vec<Option<Paragraph>>, SceneError> {
        (0..tree.nodes.len())
            .map(|index| {
                (tree.nodes[index].kind == ElementKind::Text)
                    .then(|| self.paragraph(tree, index, styles))
                    .transpose()
            })
            .collect()
    }

    /// Shapes the `<Text>` at `index`.
    fn paragraph(
        &mut self,
        tree: &ElementTree,
        index: usize,
        styles: &[Style],
    ) -> Result<Paragraph, SceneError> {
        // The nodes are in pre-order, so the element's content follows it directly.
        let end = tree.nodes[index + 1..]
            .iter()
            .position(|node| node.parent.is_none_or(|parent| (parent as usize) < index))
            .map_or(tree.nodes.len(), |length| index + 1 + length);
        let elements = || tree.nodes.iter().zip(styles).enumerate().take(end);
        for (_, (node, style)) in elements().skip(index) {
            let family = &style.text.family;
            if node.text.is_none() && !self.checked.contains(family) {
                self.fonts.check(family, node.kind, node.source.as_ref())?;
                self.checked.insert(family.clone());
            }
        }

        let root = &styles[index].text;
        let builtin = self.fonts.uses_builtin_inter();
        let emoji = (builtin
            && tree.nodes[index + 1..end]
                .iter()
                .any(|n| n.text.as_deref().is_some_and(|t| t.contains('\u{fe0f}'))))
        .then(|| self.fonts.emoji_family())
        .flatten();
        let mut monochrome_emoji = false;
        let mut builder =
            self.layouts
                .tree_builder(&mut self.fonts.context, 1.0, true, &parley_style(root));
        let mut open = vec![index];
        let mut column = Column::default();
        for (i, (node, style)) in elements().skip(index + 1) {
            while open.last().copied() != node.parent.map(|p| p as usize) {
                open.pop();
                builder.pop_style_span();
            }
            if let Some(text) = &node.text {
                let text = column.advance(text, style.text.white_space);
                let parent = &styles[*open.last().unwrap()].text;
                let mut start = 0;
                if builtin
                    && text.contains('\u{fe0f}')
                    && parent.family.eq_ignore_ascii_case(DEFAULT_FAMILY)
                {
                    for (at, cluster) in emoji_clusters(&text) {
                        let Some(family) = emoji else {
                            monochrome_emoji = true;
                            break;
                        };
                        if start < at {
                            builder.push_text(&text[start..at]);
                        }
                        // Keep the authored family on the brush for the existing
                        // system-font warning, and preserve the surrounding style.
                        let mut span = parley_style(parent);
                        span.font_family = FontFamily::Source(format!("{family}, Inter").into());
                        builder.push_style_span(span);
                        builder.push_text(cluster);
                        builder.pop_style_span();
                        start = at + cluster.len();
                    }
                }
                if start < text.len() {
                    builder.push_text(&text[start..]);
                }
            } else {
                builder.push_style_span(parley_style(&style.text));
                open.push(i);
            }
        }
        let (mut layout, text) = builder.build();
        let alignment = match root.align {
            TextAlign::Start => Alignment::Start,
            TextAlign::End => Alignment::End,
            TextAlign::Left => Alignment::Left,
            TextAlign::Center => Alignment::Center,
            TextAlign::Right => Alignment::Right,
            TextAlign::Justify => Alignment::Justify,
        };
        layout.set_alignment(alignment, AlignmentOptions::default());
        // Which font draws a character is known once there are lines.
        layout.break_all_lines(None);
        let (missing, borrowed) = self.check_characters(&layout, &text);
        Ok(Paragraph {
            layout,
            text,
            missing,
            borrowed,
            monochrome_emoji,
        })
    }

    /// Finds the characters without a glyph, and the ones that come from a font the text
    /// doesn't name.
    fn check_characters(
        &mut self,
        layout: &parley::Layout<TextBrush>,
        text: &str,
    ) -> (String, Vec<Borrowed>) {
        let mut missing = String::new();
        let mut borrowed: Vec<Borrowed> = Vec::new();
        for run in layout.lines().flat_map(|line| line.runs()) {
            let font = run.font();
            for cluster in run.clusters() {
                let characters = &text[cluster.text_range()];
                // Half an emoji, which nobody wants to see in any font.
                if characters == "\u{fffd}" {
                    continue;
                }
                if cluster.glyphs().any(|glyph| glyph.id == 0) {
                    missing.push_str(characters);
                    continue;
                }
                let family = &cluster.style().brush.family;
                if characters.trim().is_empty() {
                    continue;
                }
                let Some(lender) = self.lender(family, font) else {
                    continue;
                };
                match borrowed
                    .iter_mut()
                    .find(|b| b.font == lender && b.family == *family)
                {
                    Some(known) if known.characters.contains(characters) => {}
                    Some(known) => known.characters.push_str(characters),
                    None => borrowed.push(Borrowed {
                        characters: characters.to_string(),
                        family: family.clone(),
                        font: lender,
                    }),
                }
            }
        }
        (missing, borrowed)
    }

    /// The name of the font that lends `font`'s characters to `family`, or `None` if
    /// `family` names `font`.
    fn lender(&mut self, family: &Arc<str>, font: &parley::FontData) -> Option<Arc<str>> {
        let key = (family.clone(), font.data.id(), font.index);
        let fonts = &mut self.fonts;
        self.lenders
            .entry(key)
            .or_insert_with(|| {
                (!fonts.contains(family, font)).then(|| Arc::from(fonts.family_name_of(font)))
            })
            .clone()
    }
}

/// Where the text of a `<Text>` has got to on its line, which decides how far a tab
/// goes. White space outside `pre` is counted as parley collapses it.
#[derive(Default)]
struct Column {
    /// Characters on the current line.
    count: usize,
    /// Whether anything but a line break came last, so that a space may follow.
    in_line: bool,
    /// Whether collapsible white space waits for something to follow it.
    space_pending: bool,
}

/// How many characters apart the tab stops are, as CSS's `tab-size` has it.
const TAB_SIZE: usize = 8;

impl Column {
    /// Moves past `text`. In preformatted text it returns the tabs as spaces, because
    /// fonts have no glyph for a tab.
    fn advance<'a>(&mut self, text: &'a str, white_space: WhiteSpace) -> Cow<'a, str> {
        let preformatted = white_space == WhiteSpace::Pre;
        let mut expanded = String::new();
        for c in text.chars() {
            if !preformatted && c.is_ascii_whitespace() {
                self.space_pending = true;
                continue;
            }
            let line_break = matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}');
            // A collapsed space disappears at the start of a line and before a break.
            if std::mem::take(&mut self.space_pending) && self.in_line && !line_break {
                self.count += 1;
            }
            self.in_line = !line_break;
            if line_break {
                self.count = 0;
                expanded.push(c);
            } else if preformatted && c == '\t' {
                let spaces = TAB_SIZE - self.count % TAB_SIZE;
                self.count += spaces;
                expanded.extend(std::iter::repeat_n(' ', spaces));
            } else {
                self.count += 1;
                expanded.push(c);
            }
        }
        if preformatted && text.contains('\t') {
            Cow::Owned(expanded)
        } else {
            Cow::Borrowed(text)
        }
    }
}

/// Keep joined emoji and keycaps together. A text selector or an ordinary
/// letter with a variation selector should keep the surrounding font.
fn emoji_clusters(text: &str) -> impl Iterator<Item = (usize, &str)> {
    text.grapheme_indices(true).filter(|(_, cluster)| {
        cluster.contains('\u{fe0f}') && cluster.chars().next().is_some_and(|c| c.is_emoji_char())
    })
}

fn parley_style(style: &TextStyle) -> parley::TextStyle<'_, 'static, TextBrush> {
    parley::TextStyle {
        font_family: FontFamily::Source((&*style.family).into()),
        font_size: style.size,
        font_weight: FontWeight::new(style.weight),
        font_style: font_style(style.slant),
        // Large text gets the shapes a font has for large sizes, as in browsers
        // (`font-optical-sizing: auto`). Fonts without this axis ignore it.
        font_variations: FontVariations::List(
            vec![FontVariation::new(Tag::new(b"opsz"), style.size)].into(),
        ),
        brush: TextBrush {
            color: style.color,
            family: style.family.clone(),
        },
        line_height: match style.line_height {
            LineHeight::Normal => parley::LineHeight::NORMAL,
            LineHeight::Factor(factor) => parley::LineHeight::FontSizeRelative(factor),
            LineHeight::Px(px) => parley::LineHeight::Absolute(px),
        },
        letter_spacing: style.letter_spacing,
        text_wrap_mode: match style.white_space {
            WhiteSpace::Normal => TextWrapMode::Wrap,
            WhiteSpace::NoWrap | WhiteSpace::Pre => TextWrapMode::NoWrap,
        },
        white_space_collapse: match style.white_space {
            WhiteSpace::Normal | WhiteSpace::NoWrap => WhiteSpaceCollapse::Collapse,
            WhiteSpace::Pre => WhiteSpaceCollapse::Preserve,
        },
        ..parley::TextStyle::default()
    }
}

impl Paragraph {
    /// The size of the text for the constraints layout tries.
    pub(crate) fn measure(&mut self, available: Size<AvailableSpace>) -> Size<f32> {
        // An empty block has no size in CSS, though its layout still has one line.
        if self.text.is_empty() {
            return Size::ZERO;
        }
        let width = match available.width {
            AvailableSpace::Definite(width) => Some(width),
            AvailableSpace::MinContent => Some(self.layout.calculate_content_widths().min),
            AvailableSpace::MaxContent => None,
        };
        self.layout.break_all_lines(width);
        Size {
            // Layout adds and subtracts paddings from this width. Rounding it up (to
            // 1/64 pixel, like browsers) keeps float errors from wrapping the last word.
            width: ((self.layout.width() + 0.001) * 64.0).ceil() / 64.0,
            height: self.layout.height(),
        }
    }

    /// The first line's baseline. An empty text has none, as an empty block in CSS.
    pub(crate) fn first_baseline(&self) -> Option<f32> {
        self.layout
            .first_baseline()
            .filter(|_| !self.text.is_empty())
    }

    /// Breaks and aligns the lines for the final width of the text box.
    pub(crate) fn break_lines(&mut self, width: f32) {
        self.layout.break_all_lines(Some(width));
    }

    /// The glyphs to draw when the text box starts at `origin`.
    pub(crate) fn glyph_runs(&self, origin: Point) -> Vec<GlyphRun> {
        let mut runs = Vec::new();
        for line in self.layout.lines() {
            // A parley run can hold several glyph runs that differ in colour. Walking the
            // run's clusters alongside them finds the text of each glyph run.
            let mut run_index = None;
            let mut clusters = Vec::new();
            let mut next = 0;
            for item in line.items() {
                let PositionedLayoutItem::GlyphRun(glyph_run) = item else {
                    continue;
                };
                let run = glyph_run.run();
                if run_index != Some(run.index()) {
                    run_index = Some(run.index());
                    clusters = run.visual_clusters().collect();
                    next = 0;
                }
                let glyphs: Vec<Glyph> = glyph_run
                    .positioned_glyphs()
                    .map(|g| Glyph {
                        id: g.id,
                        x: g.x + origin.x as f32,
                        y: g.y + origin.y as f32,
                    })
                    .collect();
                let mut start = usize::MAX;
                let mut end = 0;
                let mut covered = 0;
                while let Some(cluster) = clusters.get(next) {
                    let count = cluster.glyphs().count();
                    // The rest of a ligature has no glyphs of its own. It belongs to the
                    // glyph run with the ligature's glyph, which comes before it from
                    // left to right and after it from right to left.
                    let next_ligature = run.is_rtl() && cluster.is_ligature_continuation();
                    if covered == glyphs.len() && (count > 0 || next_ligature) {
                        break;
                    }
                    covered += count;
                    next += 1;
                    let range = cluster.text_range();
                    start = start.min(range.start);
                    end = end.max(range.end);
                }
                let color = glyph_run.style().brush.color;
                if color.a == 0 || glyphs.is_empty() {
                    continue;
                }
                let font = run.font().clone();
                let (bytes, id) = font.data.into_raw_parts();
                runs.push(GlyphRun {
                    font: FontData {
                        bytes,
                        id,
                        index: font.index,
                    },
                    size: run.font_size(),
                    variations: run
                        .normalized_coords()
                        .iter()
                        .map(|c| c.to_bits())
                        .collect(),
                    synthetic_bold: run.synthesis().embolden(),
                    synthetic_slant: run.synthesis().skew(),
                    color,
                    glyphs,
                    text: self.text[start..end].to_string(),
                });
            }
        }
        runs
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FontLibrary;
    use crate::testing::{styles, test_font, test_font_bytes, test_fonts, tree};
    use oxmotion_core::FontRegistration;
    use parley::fontique::Script;
    use taffy::prelude::{TaffyMaxContent, TaffyMinContent};

    /// The paragraph of a `<Text>` given as the JSON nodes JS would produce.
    fn paragraph(nodes: &str) -> Result<Paragraph, SceneError> {
        let tree = tree(nodes);
        TextEngine::new(test_fonts()).paragraph(&tree, 0, &styles(&tree))
    }

    /// A `<Text>` with `style` (JSON) around one string.
    fn simple(style: &str, text: &str) -> Paragraph {
        paragraph(&format!(
            r#"[{{"kind":"Text","parent":null,"style":{style}}},{{"kind":"Run","parent":0,"text":{text:?}}}]"#
        ))
        .unwrap()
    }

    /// The text of each line, after breaking at `width`.
    fn lines(paragraph: &mut Paragraph, width: f32) -> Vec<String> {
        paragraph.break_lines(width);
        paragraph
            .layout
            .lines()
            .map(|line| paragraph.text[line.text_range()].trim_end().to_string())
            .collect()
    }

    fn runs(paragraph: &mut Paragraph, width: f32) -> Vec<String> {
        paragraph.break_lines(width);
        let runs = paragraph.glyph_runs(Point::new(0.0, 0.0));
        runs.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn text_measured_without_a_limit_fits_on_one_line_in_that_width() {
        let mut p = simple(r#"{"fontFamily":"Test","fontSize":33}"#, "one two three");
        let size = p.measure(Size::MAX_CONTENT);
        assert_eq!(lines(&mut p, size.width), ["one two three"]);
        assert_eq!(lines(&mut p, size.width - 1.0), ["one two", "three"]);
        let narrow = p.measure(Size::MIN_CONTENT);
        assert_eq!(lines(&mut p, narrow.width), ["one", "two", "three"]);
        assert_eq!(narrow.height, 3.0 * size.height);
    }

    #[test]
    fn white_space_controls_collapsing_and_wrapping() {
        let p = |white_space: &str| {
            let style = format!(r#"{{"fontFamily":"Test","whiteSpace":"{white_space}"}}"#);
            lines(&mut simple(&style, "a  b\nc"), 1.0)
        };
        assert_eq!(p("normal"), ["a", "b", "c"]);
        assert_eq!(p("nowrap"), ["a b c"]);
        assert_eq!(p("pre"), ["a  b", "c"]);
    }

    #[test]
    fn line_height_sets_the_distance_between_lines() {
        let height = |style: &str| {
            simple(
                &format!(r#"{{"fontFamily":"Test","fontSize":20{style}}}"#),
                "x",
            )
            .measure(Size::MAX_CONTENT)
            .height
        };
        assert_eq!(height(r#","lineHeight":1.5"#), 30.0);
        assert_eq!(height(r#","lineHeight":"44px""#), 44.0);
        // Quicksand asks for 1.25 times the font size.
        assert_eq!(height(""), 25.0);
    }

    #[test]
    fn spans_split_the_text_into_runs() {
        let mut p = paragraph(
            r##"[
                {"kind":"Text","parent":null,"style":{"fontFamily":"Test","fontSize":20}},
                {"kind":"Run","parent":0,"text":"one "},
                {"kind":"Span","parent":0,"style":{"color":"red"}},
                {"kind":"Run","parent":2,"text":"two "},
                {"kind":"Span","parent":2,"style":{"fontSize":40}},
                {"kind":"Run","parent":4,"text":"three"},
                {"kind":"Run","parent":0,"text":" four"}
            ]"##,
        )
        .unwrap();
        let runs: Vec<String> = runs(&mut p, 1000.0)
            .iter()
            .map(|run| {
                let (text, rest) = run[6..].split_once("\"  ").unwrap();
                format!("{text}|{}", &rest[rest.find("size").unwrap()..])
            })
            .collect();
        assert_eq!(
            runs,
            [
                "one |size=20  #000000",
                "two |size=20  #ff0000",
                "three|size=40  #ff0000",
                " four|size=20  #000000",
            ]
        );
    }

    #[test]
    fn alignment_moves_lines_inside_the_box() {
        let first_x = |align: &str| {
            let style = format!(r#"{{"fontFamily":"Test","textAlign":"{align}"}}"#);
            let mut p = simple(&style, "x");
            p.break_lines(100.0);
            p.glyph_runs(Point::new(10.0, 0.0))[0].glyphs[0].x
        };
        let width = simple(r#"{"fontFamily":"Test"}"#, "x")
            .layout
            .calculate_content_widths()
            .max;
        assert_eq!(first_x("left"), 10.0);
        assert!((first_x("right") - (110.0 - width)).abs() < 0.01);
        assert!((first_x("center") - (110.0 + 10.0 - width) / 2.0).abs() < 0.01);
    }

    #[test]
    fn weights_come_from_the_variable_font_and_italics_are_synthesised() {
        let run = |style: &str| {
            let mut p = simple(style, "x");
            p.break_lines(100.0);
            p.glyph_runs(Point::default()).remove(0)
        };
        let regular = run(r#"{"fontFamily":"Test"}"#);
        let bold = run(r#"{"fontFamily":"Test","fontWeight":700}"#);
        assert_ne!(regular.variations, bold.variations);
        assert!(!bold.synthetic_bold);
        assert_eq!(regular.synthetic_slant, None);
        let italic = run(r#"{"fontFamily":"Test","fontStyle":"italic"}"#);
        assert!(italic.synthetic_slant.is_some_and(|degrees| degrees > 0.0));
    }

    #[test]
    fn text_without_a_family_uses_the_built_in_font() {
        let run = |style: &str| {
            let mut p = simple(style, "x");
            p.break_lines(100.0);
            p.glyph_runs(Point::default()).remove(0)
        };
        // Each test library numbers its fonts itself, so only the files can be compared.
        let file = |style: &str| (*run(style).font.bytes).as_ref().len();
        assert_eq!(file("{}"), file(r#"{"fontFamily":"Inter"}"#));
        assert_ne!(file("{}"), file(r#"{"fontFamily":"Test"}"#));
        let bold = run(r#"{"fontWeight":900}"#);
        assert!(!bold.synthetic_bold);
        assert_ne!(bold.variations, run("{}").variations);
    }

    /// The length of the font file that draws the text of a `<Text>` with `style`.
    fn drawn_file_len(fonts: FontLibrary, style: &str) -> usize {
        let tree = tree(&format!(
            r#"[{{"kind":"Text","parent":null,"style":{style}}},{{"kind":"Run","parent":0,"text":"x"}}]"#
        ));
        let mut p = TextEngine::new(fonts)
            .paragraph(&tree, 0, &styles(&tree))
            .unwrap();
        p.break_lines(100.0);
        (*p.glyph_runs(Point::default()).remove(0).font.bytes)
            .as_ref()
            .len()
    }

    #[test]
    fn a_project_font_named_inter_replaces_the_built_in_one_at_every_weight() {
        let test_font_len = test_font_bytes().len();
        for name in ["Inter", "inter"] {
            let mut fonts = FontLibrary::without_system_fonts();
            let registration = FontRegistration {
                weight: Some(700.0),
                ..test_font(name)
            };
            fonts.register(&registration, test_font_bytes()).unwrap();
            for weight in [300, 400, 700] {
                let style = format!(r#"{{"fontWeight":{weight}}}"#);
                assert_eq!(
                    drawn_file_len(fonts.clone(), &style),
                    test_font_len,
                    "{name} at weight {weight}"
                );
            }
        }
    }

    #[test]
    fn a_failed_font_named_inter_leaves_the_built_in_one() {
        let mut fonts = FontLibrary::without_system_fonts();
        assert!(fonts.register(&test_font("Inter"), b"x".to_vec()).is_err());
        let inter_len = include_bytes!("../assets/Inter.ttf").len();
        assert_eq!(drawn_file_len(fonts, "{}"), inter_len);
    }

    #[test]
    fn large_text_gets_the_shapes_for_large_sizes() {
        let variations = |size: u32| {
            let mut p = simple(&format!(r#"{{"fontSize":{size}}}"#), "x");
            p.break_lines(100.0);
            p.glyph_runs(Point::default())[0].variations.clone()
        };
        // Inter's optical sizes go from 14 to 32.
        assert_ne!(variations(14), variations(32));
        assert_eq!(variations(32), variations(200));
    }

    #[test]
    fn characters_without_a_glyph_are_reported() {
        let p = simple(r#"{"fontFamily":"Test"}"#, "a漢b字");
        assert_eq!(p.missing, "漢字");
        assert_eq!(p.borrowed, []);
        // What is left of an emoji that a typewriter effect cuts in half.
        assert_eq!(simple(r#"{"fontFamily":"Test"}"#, "a\u{fffd}").missing, "");
    }

    #[test]
    fn emoji_presentation_keeps_the_whole_grapheme() {
        let text = "A\u{fe0f} \u{2764}\u{fe0e} \u{2764} \u{2764}\u{fe0f}\u{200d}\u{1f525} 1\u{fe0f}\u{20e3}";
        let picked: Vec<_> = emoji_clusters(text).map(|(_, s)| s).collect();
        assert_eq!(
            picked,
            ["\u{2764}\u{fe0f}\u{200d}\u{1f525}", "1\u{fe0f}\u{20e3}"]
        );
    }

    #[test]
    fn a_missing_colour_font_is_reported_for_inter_only() {
        let text =
            r#"[{"kind":"Text","parent":null},{"kind":"Run","parent":0,"text":"\u2764\ufe0f"}]"#;
        let p = paragraph(text).unwrap();
        assert!(p.monochrome_emoji);
        assert_eq!(p.text, "\u{2764}\u{fe0f}");
        assert!(!simple("{}", "\u{2764}").monochrome_emoji);
        let custom = text.replace(
            r#""parent":null"#,
            r#""parent":null,"style":{"fontFamily":"Test"}"#,
        );
        assert!(!paragraph(&custom).unwrap().monochrome_emoji);

        let mut fonts = test_fonts();
        fonts
            .register(&test_font("Inter"), test_font_bytes())
            .unwrap();
        let tree = tree(text);
        let p = TextEngine::new(fonts)
            .paragraph(&tree, 0, &styles(&tree))
            .unwrap();
        assert!(!p.monochrome_emoji);
    }

    #[test]
    fn quoted_text_escapes_only_control_characters() {
        // Hindi has combining marks, and a family emoji is held together by joiners.
        for text in ["हिन्दी", "\u{1f469}\u{200d}\u{1f469}\u{200d}\u{1f466}"] {
            assert_eq!(quoted(text), format!("\"{text}\""));
        }
        assert_eq!(quoted("a\u{7}\n\t"), r#""a\u{7}\n\t""#);
    }

    #[test]
    fn characters_from_a_font_that_was_not_named_are_reported() {
        let mut fonts = test_fonts();
        // Installed fonts can't be used in a test, so Inter stands in for Cyrillic.
        let collection = &mut fonts.context.collection;
        let inter = collection.family_id("Inter").unwrap();
        collection.append_fallbacks(Script::from_bytes(*b"Cyrl"), std::iter::once(inter));
        let mut engine = TextEngine::new(fonts);
        let mut borrowed = |family: &str| {
            let tree = tree(&format!(
                r#"[
                    {{"kind":"Text","parent":null,"style":{{"fontFamily":"{family}"}}}},
                    {{"kind":"Run","parent":0,"text":"a Жд Ж"}}
                ]"#
            ));
            let paragraph = engine.paragraph(&tree, 0, &styles(&tree)).unwrap();
            assert_eq!(paragraph.missing, "");
            let messages = paragraph.borrowed.iter().map(ToString::to_string);
            messages.collect::<Vec<String>>()
        };
        assert_eq!(
            borrowed("Test"),
            [
                "\"Жд\" isn't in the font \"Test\", so this machine's \"Inter\" draws it. It can look different on another machine; add a font that has it to fontFamily"
            ]
        );
        assert_eq!(borrowed("Test, Inter"), [""; 0]);
        assert_eq!(borrowed("Test, sans-serif"), [""; 0]);
    }

    #[test]
    fn a_borrowed_font_is_named_as_the_project_registered_it() {
        let mut fonts = FontLibrary::without_system_fonts();
        fonts
            .register(&test_font("Brand"), test_font_bytes())
            .unwrap();
        // Quicksand has U+01C4 and Inter doesn't, so Brand draws it for "Inter". Its file
        // calls the family "Quicksand Light", which the message must not say.
        let collection = &mut fonts.context.collection;
        let brand = collection.family_id("Brand").unwrap();
        collection.append_fallbacks(Script::from_bytes(*b"Latn"), std::iter::once(brand));
        let mut engine = TextEngine::new(fonts);
        let tree = tree(
            r#"[
                {"kind":"Text","parent":null,"style":{"fontFamily":"Inter"}},
                {"kind":"Run","parent":0,"text":"Ǆ"}
            ]"#,
        );
        let paragraph = engine.paragraph(&tree, 0, &styles(&tree)).unwrap();
        assert_eq!(paragraph.missing, "");
        let messages: Vec<String> = paragraph.borrowed.iter().map(ToString::to_string).collect();
        assert_eq!(
            messages,
            [
                "\"Ǆ\" isn't in the font \"Inter\", so this machine's \"Brand\" draws it. It can look different on another machine; add a font that has it to fontFamily"
            ]
        );
    }

    #[test]
    fn an_unknown_family_names_the_element() {
        let error = paragraph(
            r#"[
                {"kind":"Text","parent":null,"style":{"fontFamily":"Test"}},
                {"kind":"Span","parent":0,"style":{"fontFamily":"Tset"},
                 "source":{"file":"src/A.tsx","line":4,"column":9}},
                {"kind":"Run","parent":1,"text":"x"}
            ]"#,
        )
        .err()
        .unwrap();
        assert_eq!(
            error.to_string(),
            "src/A.tsx:4:9: <Span>: there is no font family \"Tset\"; available: Test, Inter"
        );
    }

    #[test]
    fn an_invalid_family_list_names_the_element() {
        let error = paragraph(
            r#"[
                {"kind":"Text","parent":null,"style":{"fontFamily":"Test,,"},
                 "source":{"file":"src/A.tsx","line":4,"column":9}}
            ]"#,
        )
        .err()
        .unwrap();
        assert_eq!(
            error.to_string(),
            "src/A.tsx:4:9: <Text>: \"Test,,\" isn't a valid fontFamily; write names like \"Inter\" or \"Inter, sans-serif\""
        );
    }

    #[test]
    fn tabs_in_preformatted_text_advance_to_every_8th_character() {
        for (text, expected) in [
            ("a\tb", "a       b"),
            ("12345678\tb", "12345678        b"),
            ("ab\n\tc", "ab\n        c"),
        ] {
            let mut p = simple(r#"{"fontFamily":"Test","whiteSpace":"pre"}"#, text);
            assert_eq!(p.text, expected, "{text:?}");
            p.break_lines(1000.0);
            assert_eq!(p.missing, "", "{text:?}");
        }
    }

    #[test]
    fn tab_columns_continue_across_runs_and_spans() {
        let text = |root: &str, first: &str| {
            paragraph(&format!(
                r#"[
                    {{"kind":"Text","parent":null,"style":{{"fontFamily":"Test","whiteSpace":"{root}"}}}},
                    {{"kind":"Run","parent":0,"text":{first:?}}},
                    {{"kind":"Span","parent":0,"style":{{"whiteSpace":"pre"}}}},
                    {{"kind":"Run","parent":2,"text":"\td"}}
                ]"#
            ))
            .unwrap()
            .text
        };
        assert_eq!(text("pre", "abc"), "abc     d");
        // Collapsed white space counts as what is left of it.
        assert_eq!(text("normal", "  a   b "), "a b     d");
    }

    #[test]
    fn empty_text_has_no_size() {
        let empty = [
            paragraph(r#"[{"kind":"Text","parent":null,"style":{"fontFamily":"Test"}}]"#).unwrap(),
            simple(r#"{"fontFamily":"Test"}"#, " \n "),
        ];
        for mut p in empty {
            for available in [Size::MAX_CONTENT, Size::MIN_CONTENT] {
                assert_eq!(p.measure(available), Size::ZERO);
            }
        }
    }

    /// The text and colour of each glyph run, in visual order.
    fn run_texts(nodes: &str) -> Vec<(String, Color)> {
        let mut p = paragraph(nodes).unwrap();
        p.break_lines(1000.0);
        let runs = p.glyph_runs(Point::default());
        runs.into_iter().map(|run| (run.text, run.color)).collect()
    }

    /// "office" with `start` in red and "ice" in black. The font has an "ffi" ligature,
    /// which takes the colour of its first letter.
    fn two_colors(start: &str) -> Vec<(String, Color)> {
        run_texts(&format!(
            r#"[
                {{"kind":"Text","parent":null,"style":{{"fontFamily":"Test"}}}},
                {{"kind":"Span","parent":0,"style":{{"color":"red"}}}},
                {{"kind":"Run","parent":1,"text":"{start}"}},
                {{"kind":"Run","parent":0,"text":"ice"}}
            ]"#
        ))
    }

    const RED: Color = Color::rgba(255, 0, 0, 255);

    #[test]
    fn a_ligature_keeps_all_its_letters() {
        let mut p = simple(r#"{"fontFamily":"Test"}"#, "office");
        p.break_lines(1000.0);
        let runs = p.glyph_runs(Point::default());
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].text, "office");
        assert!(runs[0].glyphs.len() < 6, "no ligature");
    }

    #[test]
    fn a_ligature_next_to_a_colour_change_keeps_its_letters() {
        assert_eq!(
            two_colors("off"),
            [("offi".into(), RED), ("ce".into(), Color::BLACK)]
        );
    }

    #[test]
    fn right_to_left_ligatures_keep_their_letters() {
        // U+202E overrides the direction and gets a run of its own. Right to left the
        // font only joins the two f's.
        assert_eq!(
            two_colors("\u{202e}off"),
            [
                ("\u{202e}".into(), RED),
                ("ice".into(), Color::BLACK),
                ("off".into(), RED),
            ]
        );
    }

    #[test]
    fn empty_and_invisible_text_draws_nothing() {
        assert_eq!(
            runs(&mut simple(r#"{"fontFamily":"Test"}"#, " "), 100.0),
            [""; 0]
        );
        assert_eq!(
            runs(
                &mut simple(r#"{"fontFamily":"Test","fontSize":0}"#, "x"),
                100.0
            )
            .len(),
            1
        );
        assert_eq!(
            runs(
                &mut simple(r#"{"fontFamily":"Test","color":"transparent"}"#, "x"),
                100.0
            ),
            [""; 0]
        );
    }
}
