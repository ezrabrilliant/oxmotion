//! Frosted glass: `DisplayItem::Backdrop`.

use super::*;

fn glass(shape: RoundedRect, std_dev: f32) -> DisplayItem {
    glass_in(shape, std_dev, 0, Transform::IDENTITY)
}

fn glass_in(
    shape: RoundedRect,
    std_dev: f32,
    own_layers: usize,
    transform: Transform,
) -> DisplayItem {
    DisplayItem::Backdrop {
        shape,
        std_dev,
        own_layers,
        transform,
    }
}

fn group(opacity: f32, blend: BlendMode) -> DisplayItem {
    push(Layer::Group { opacity, blend })
}

/// How much white there is behind a glass from `start` to `end`, at `x`, from 0 to 255. The white
/// starts at `edge`. The glass sees itself as in a mirror at both ends.
fn exact_glass(x: f64, edge: f64, (start, end): (f64, f64), std_dev: f64) -> f64 {
    let steps = 4000;
    let width = end - start;
    let (mut sum, mut all) = (0.0, 0.0);
    for i in 0..steps {
        let offset = (f64::from(i) + 0.5) / f64::from(steps) * 8.0 - 4.0;
        let weight = (-0.5 * offset * offset).exp();
        let place = (x + offset * std_dev - start).rem_euclid(2.0 * width);
        let place = start + place.min(2.0 * width - place);
        sum += if place >= edge { weight } else { 0.0 };
        all += weight;
    }
    sum / all * 255.0
}

/// Black, and white from `edge` on.
fn half_white(edge: f64) -> [DisplayItem; 2] {
    [
        solid(sharp(-500.0, -500.0, 1000.0, 1000.0), Color::BLACK),
        solid(sharp(edge, -500.0, 1000.0, 1000.0), WHITE),
    ]
}

fn wide(width: u32, height: u32, items: Vec<DisplayItem>) -> FrameBuffer {
    render(&DisplayList {
        width,
        height,
        items,
    })
}

#[test]
fn glass_blurs_what_is_behind_it_and_nothing_else() {
    for std_dev in [1.0, 2.5, 4.0, 7.0, 20.0, 90.0] {
        let mut items = half_white(61.0).to_vec();
        items.push(glass(sharp(20.0, 5.0, 100.0, 30.0), std_dev));
        // This is in front of it.
        items.push(solid(sharp(100.0, 20.0, 10.0, 5.0), RED));
        let frame = wide(140, 40, items);
        for x in 0..140 {
            let at = f64::from(x) + 0.5;
            let expected = if (20..120).contains(&x) {
                exact_glass(at, 61.0, (20.0, 120.0), f64::from(std_dev))
            } else if x < 61 {
                0.0
            } else {
                255.0
            };
            let [r, .., a] = frame.pixel(x, 10);
            assert_eq!(a, 255);
            assert!(
                (f64::from(r) - expected).abs() <= 2.5,
                "blur {std_dev} at {x}: {r} instead of {expected}"
            );
        }
        assert_eq!(frame.pixel(105, 22), [255, 0, 0, 255]);
        assert_eq!(frame.pixel(60, 4), [0, 0, 0, 255]);
        assert_eq!(frame.pixel(61, 35), [255, 255, 255, 255]);
    }
}

#[test]
fn colors_from_outside_of_the_glass_stay_outside() {
    let frame = draw(vec![
        solid(sharp(0.0, 0.0, 40.0, 40.0), RED),
        solid(sharp(10.0, 10.0, 20.0, 20.0), BLUE),
        glass(sharp(10.0, 10.0, 20.0, 20.0), 6.0),
    ]);
    for (x, y) in [(10, 10), (20, 20), (29, 29), (29, 15)] {
        assert_eq!(frame.pixel(x, y), [0, 0, 255, 255]);
    }
    assert_eq!(frame.pixel(9, 20), [255, 0, 0, 255]);
}

#[test]
fn glass_can_be_turned_and_scaled() {
    // The blur is as wide in the frame in every direction, and so is the edge behind it.
    for (scale, degrees) in [
        (1.0, 0.0),
        (8.0, 0.0),
        (0.25, 30.0),
        (3.0, 90.0),
        (1.0, 200.0),
    ] {
        let place = Transform::translate(60.0, 60.0)
            .then_inner(&Transform::rotate(f64::to_radians(degrees)))
            .then_inner(&Transform::scale(scale, scale));
        let side = 400.0 / scale;
        let mut items = half_white(60.0).to_vec();
        items.push(glass_in(
            sharp(-side / 2.0, -side / 2.0, side, side),
            (12.0 / scale) as f32,
            0,
            place,
        ));
        let frame = wide(120, 120, items);
        for x in (2..120).step_by(9) {
            for y in [3, 60, 117] {
                let at = f64::from(x) + 0.5;
                let expected = exact_glass(at, 60.0, (-1000.0, 1000.0), 12.0);
                let [r, ..] = frame.pixel(x, y);
                assert!(
                    (f64::from(r) - expected).abs() <= 3.0,
                    "{scale} {degrees}: {r} instead of {expected} at {x}, {y}"
                );
            }
        }
    }
}

#[test]
fn glass_has_round_corners() {
    let shape = round(sharp(0.0, 0.0, 40.0, 40.0), [20.0; 4]);
    let mut items = half_white(20.0).to_vec();
    items.push(glass(shape, 10.0));
    let frame = draw(items);
    assert_eq!(frame.pixel(1, 1), [0, 0, 0, 255]);
    assert_eq!(frame.pixel(38, 38), [255, 255, 255, 255]);
    assert!((20..125).contains(&frame.pixel(10, 20)[0]));
}

#[test]
fn the_layers_of_the_glass_itself_do_not_change_what_is_behind() {
    let with = |layers: Vec<DisplayItem>| {
        let count = layers.len();
        let mut items = half_white(20.0).to_vec();
        items.extend(layers);
        items.push(glass_in(
            sharp(0.0, 0.0, 40.0, 40.0),
            5.0,
            count,
            Transform::IDENTITY,
        ));
        draw(items)
    };
    let plain = with(vec![]);
    let blurred = plain.pixel(14, 20)[0];
    assert!(blurred > 20, "{blurred}");

    // Half of the glass, half of what is behind it.
    let faded = with(vec![group(0.5, BlendMode::Normal)]);
    assert!(faded.pixel(14, 20)[0].abs_diff(blurred / 2) <= 1);
    let right = plain.pixel(26, 20)[0];
    assert!(faded.pixel(26, 20)[0].abs_diff(right / 2 + 128) <= 1);

    let clip = push(Layer::Clip(Shape::Rounded(sharp(0.0, 0.0, 40.0, 20.0))));
    let clipped = with(vec![group(1.0, BlendMode::Normal), clip]);
    assert_eq!(clipped.pixel(14, 10), plain.pixel(14, 10));
    assert_eq!(clipped.pixel(14, 30), [0, 0, 0, 255]);

    // The difference between what is there and its blurred picture.
    let difference = with(vec![group(1.0, BlendMode::Difference)]);
    assert!(difference.pixel(14, 20)[0].abs_diff(blurred) <= 1);
    assert!(difference.pixel(26, 20)[0].abs_diff(255 - right) <= 1);
}

#[test]
fn glass_looks_the_same_in_a_parent_that_fades_or_filters() {
    let inside = |layers: Vec<DisplayItem>| {
        let count = layers.len();
        let mut items = half_white(20.0).to_vec();
        items.extend(layers);
        // Also what the parent has drawn is behind the glass.
        items.push(solid(sharp(0.0, 0.0, 40.0, 10.0), RED));
        items.push(glass(sharp(0.0, 0.0, 40.0, 40.0), 3.0));
        items.extend((0..count).map(|_| DisplayItem::Pop));
        draw(items)
    };
    let plain = inside(vec![]);
    let nearly = inside(vec![group(0.999, BlendMode::Normal)]);
    let filter = inside(vec![push(Layer::Filter(Filter::Blur { std_dev: 0.0 }))]);
    let half = inside(vec![group(0.5, BlendMode::Normal)]);
    for (x, y) in [(2, 2), (18, 9), (18, 20), (22, 30), (36, 12)] {
        let expected = plain.pixel(x, y);
        assert_close(nearly.pixel(x, y), expected);
        assert_close(filter.pixel(x, y), expected);
        let below = if x < 20 { 0 } else { 255 };
        let mixed = |channel: usize| (u16::from(expected[channel]) + below).div_ceil(2) as u8;
        assert_close(half.pixel(x, y), [mixed(0), mixed(1), mixed(2), 255]);
    }
    // What a parent hides isn't behind the glass.
    let clip = push(Layer::Clip(Shape::Rounded(sharp(0.0, 0.0, 40.0, 5.0))));
    let clipped = inside(vec![clip]);
    assert!(clipped.pixel(5, 4)[0] < plain.pixel(5, 4)[0] - 50);
    assert_eq!(clipped.pixel(5, 6), [0, 0, 0, 255]);
}

#[test]
fn glass_in_a_blended_group_sees_only_that_group() {
    let frame = draw(vec![
        solid(sharp(0.0, 0.0, 40.0, 40.0), Color::rgba(200, 200, 200, 255)),
        group(1.0, BlendMode::Multiply),
        solid(sharp(0.0, 0.0, 20.0, 40.0), RED),
        glass(sharp(0.0, 0.0, 40.0, 40.0), 4.0),
        DisplayItem::Pop,
    ]);
    // Far from the red, nothing is behind the glass.
    assert_eq!(frame.pixel(39, 20), [200, 200, 200, 255]);
    let [r, g, b, a] = frame.pixel(24, 20);
    assert_eq!((r, a), (200, 255));
    assert!(g == b && (130..190).contains(&g), "{g} {b}");
}

#[test]
fn glass_behind_glass_is_part_of_what_is_behind() {
    let both = |first: f32, second: f32| {
        let mut items = half_white(50.0).to_vec();
        items.push(glass(sharp(-200.0, 0.0, 500.0, 40.0), first));
        items.push(glass(sharp(-200.0, 0.0, 500.0, 40.0), second));
        wide(100, 40, items)
    };
    // Two blurs are one, whose variance is the sum of theirs.
    let frame = both(6.0, 8.0);
    for x in (0..100).step_by(5) {
        let expected = exact_glass(f64::from(x) + 0.5, 50.0, (-200.0, 300.0), 10.0);
        let [r, ..] = frame.pixel(x, 20);
        assert!(
            (f64::from(r) - expected).abs() <= 3.0,
            "{r} instead of {expected} at {x}"
        );
    }
}

#[test]
fn behind_glass_a_transparent_frame_is_black() {
    // As in the video. Nothing sharp shines through.
    let white = solid(sharp(0.0, 0.0, 20.0, 40.0), WHITE);
    let shape = sharp(0.0, 0.0, 40.0, 40.0);
    let frame = draw(vec![white, glass(shape, 5.0)]);
    let black = draw(
        [
            half_white(500.0).to_vec(),
            vec![solid(sharp(0.0, 0.0, 20.0, 40.0), WHITE), glass(shape, 5.0)],
        ]
        .concat(),
    );
    assert!(frame.pixel(18, 20)[0] < 180);
    for x in 0..40 {
        assert_eq!(frame.pixel(x, 20), black.pixel(x, 20), "{x}");
    }
    // Where nothing at all is behind it, nothing is drawn.
    let empty = draw(vec![glass(shape, 5.0)]);
    assert_eq!(empty.pixel(20, 20), [0; 4]);
}

#[test]
fn glass_at_the_edge_of_the_frame_sees_what_is_outside() {
    // Large enough that only the part around the frame is looked at.
    let mut items = half_white(-3.0).to_vec();
    items.push(glass(sharp(-1e7, -1e7, 2e7, 2e7), 6.0));
    let frame = draw(items);
    for x in [0, 5, 20] {
        let expected = exact_glass(f64::from(x) + 0.5, -3.0, (-1e7, 1e7), 6.0);
        let [r, ..] = frame.pixel(x, 20);
        assert!((f64::from(r) - expected).abs() <= 2.5, "{r} {expected}");
    }
}

#[test]
fn extreme_glass_does_not_panic() {
    let shapes = [
        sharp(0.0, 0.0, 40.0, 40.0),
        sharp(10.0, 10.0, 0.0, 20.0),
        sharp(-1e300, -1e300, 2e300, 2e300),
        sharp(50.0, 50.0, 10.0, 10.0),
        sharp(0.0, 0.0, f64::INFINITY, 1.0),
        sharp(f64::NAN, 0.0, 1.0, 1.0),
        sharp(0.0, 0.0, 1e-9, 40.0),
    ];
    let transforms = [
        Transform::IDENTITY,
        Transform::scale(1e9, 1e-9),
        Transform::scale(0.0, 1.0),
        Transform::scale(1e300, 1e300),
        Transform([1.0, 1.0, 1.0, 1.0 + 1e-9, 0.0, 0.0]),
        Transform([f64::NAN; 6]),
    ];
    for shape in shapes {
        for transform in transforms {
            for std_dev in [
                -1.0,
                0.0,
                1e-30,
                1.0,
                1e9,
                f32::MAX,
                f32::INFINITY,
                f32::NAN,
            ] {
                let mut items = half_white(20.0).to_vec();
                items.push(glass_in(shape, std_dev, 0, transform));
                CpuRasterizer::new(0).render(&list(items)).unwrap();
            }
        }
    }
    // More own layers than there are.
    draw(vec![glass_in(
        sharp(0.0, 0.0, 40.0, 40.0),
        3.0,
        7,
        Transform::IDENTITY,
    )]);
    // Layers that are never closed, and one that never was open.
    let mut items = half_white(20.0).to_vec();
    items.insert(1, DisplayItem::Pop);
    items.push(group(0.5, BlendMode::Normal));
    items.push(glass(sharp(0.0, 0.0, 40.0, 40.0), 3.0));
    draw(items);
}

#[test]
fn a_rasterizer_with_threads_can_draw_glass() {
    let mut items = half_white(20.0).to_vec();
    items.push(glass(sharp(0.0, 0.0, 40.0, 40.0), 3.0));
    let list = list(items);
    let one = CpuRasterizer::new(0).render(&list).unwrap();
    assert!(CpuRasterizer::new(3).render(&list).unwrap() == one);
}

#[test]
fn glass_can_see_a_path_outside_the_frame() {
    let behind = |item| draw(vec![item, glass(sharp(-20.0, 0.0, 60.0, 40.0), 8.0)]);
    let expected = behind(solid(sharp(-20.0, 0.0, 16.0, 40.0), RED));
    assert!(expected.pixel(0, 20)[0] > 0);
    let path = filled_path("M0 0 H16 V40 H0Z", Transform::translate(-20.0, 0.0));
    assert_eq!(behind(path), expected);
}

#[test]
fn glass_moving_past_a_solid_background_has_no_dark_border() {
    let yellow = Color::rgba(255, 204, 0, 255);
    for radius in [4.0, 16.0, 40.0] {
        for transform in [
            Transform::translate(11.0, 7.0),
            Transform([1.2, 0.0, 0.0, 1.2, -4.0, -4.0]),
        ] {
            let frame = draw(vec![
                solid(sharp(0.0, 0.0, 40.0, 40.0), yellow),
                glass_in(sharp(0.0, 0.0, 40.0, 40.0), radius, 0, transform),
            ]);
            for (x, y) in [(39, 39), (39, 20), (20, 39), (0, 0)] {
                let [r, g, b, a] = frame.pixel(x, y);
                assert!(
                    r >= 253 && g.abs_diff(204) <= 2 && b == 0 && a == 255,
                    "{radius} at {x},{y}: {r} {g} {b} {a}"
                );
            }
        }
    }
}
