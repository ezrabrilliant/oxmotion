//! What the window shows.

use std::sync::Arc;

use eframe::egui::{
    self, Align, Align2, Area, CentralPanel, Color32, Context, CornerRadius, EventFilter, Frame,
    Key, Label, Layout, Margin, Modifiers, Panel, Pos2, Rect, Response, RichText, ScrollArea,
    Sense, Stroke, StrokeKind, TextStyle, TextureHandle, TextureOptions, Ui, Vec2, WidgetInfo,
    pos2, vec2,
};
use oxmotion_render::{CompositionInfo, LogLevel, LogMessage};

use crate::look::{self, ACCENT, DIM, ERROR, ERROR_PANEL, LINE, RAISED, STAGE, TEXT, WARNING};
use crate::playback::{Playback, timecode};
use crate::session::{Drawing, MixedSound, Ready, Session, Source, Status};
use crate::speaker::Speaker;
use crate::watch::Watcher;

/// The preview. It loads the project on threads of its own, and again when a file changes.
pub struct App {
    // Dropped before the session, because it tells the session what to do.
    _watcher: Option<Watcher>,
    session: Arc<Session>,
    /// Why changed files aren't noticed.
    watch_error: Option<String>,
    /// The id of the composition that is on.
    composition: String,
    playback: Playback,
    shown: Option<Shown>,
    /// How many frames were left out since the video started, because they weren't ready.
    dropped: u32,
    /// Whether the messages are open. Until somebody decides, they open by themselves when
    /// there is one.
    messages: Option<bool>,
    speaker: Speaker,
    /// The sound of the composition that is on.
    sound: MixedSound,
    is_muted: bool,
    /// Whether the pointer holds the timeline. The video stands still then, and the sound does
    /// too.
    is_held: bool,
}

/// The frame in the window. It stays until the next one is ready.
struct Shown {
    composition: String,
    key: (u64, u32),
    /// The last frame that could be drawn, which can be an older one than this.
    texture: Option<TextureHandle>,
    error: Option<Arc<str>>,
    logs: Arc<[LogMessage]>,
}

impl App {
    /// Opens a project in the window of `ctx`.
    pub fn new(ctx: &Context, source: Source) -> std::io::Result<Self> {
        look::apply(ctx);
        let root = source.root.clone();
        let window = ctx.clone();
        let session = Arc::new(Session::start(source, move || window.request_repaint())?);
        let reloaded = Arc::clone(&session);
        let watcher = Watcher::start(&root, move || reloaded.reload());
        let watch_error = watcher.as_ref().err().map(ToString::to_string);
        Ok(App {
            _watcher: watcher.ok(),
            session,
            watch_error,
            composition: String::new(),
            playback: Playback::default(),
            shown: None,
            dropped: 0,
            messages: None,
            speaker: Speaker::new()?,
            sound: Ok(None),
            is_muted: false,
            is_held: false,
        })
    }

    /// Draws the window's content.
    pub fn show(&mut self, ui: &mut Ui) {
        // Some network folders don't report changes.
        if ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::F5)) {
            self.session.reload();
        }
        let status = self.session.status();
        let known = |id: &str| status.compositions.iter().find(|c| c.id == id);
        let info = known(&self.composition)
            .or(status.compositions.first())
            .cloned();
        if let Some(info) = &info {
            self.choose(&info.id);
            self.keys(ui, info);
            self.advance(ui, info);
        }
        let messages = self.message_lines(&status);
        if !messages.is_empty() && self.messages.is_none() {
            self.messages = Some(true);
        }

        let panel = Frame::new()
            .fill(look::PANEL)
            .inner_margin(Margin::same(12));
        Panel::left("compositions")
            .default_size(220.0)
            .size_range(140.0..=480.0)
            .frame(panel)
            .show(ui, |ui| self.side(ui, &status));
        if let Some(info) = &info {
            Panel::bottom("controls")
                .resizable(false)
                .frame(panel)
                .show(ui, |ui| self.controls(ui, info, messages.len()));
        }
        if self.messages == Some(true) {
            Panel::bottom("messages")
                .resizable(true)
                .default_size(130.0)
                .size_range(60.0..=600.0)
                .frame(panel)
                .show(ui, |ui| show_messages(ui, &messages));
        }
        CentralPanel::default()
            .frame(Frame::new().fill(STAGE))
            .show(ui, |ui| self.stage(ui, info.as_ref(), &status));
    }

    /// Puts a composition on. Another one than before starts at its first frame.
    fn choose(&mut self, id: &str) {
        if self.composition != id {
            self.composition = id.to_string();
            self.playback = Playback::default();
            self.dropped = 0;
        }
    }

    fn keys(&mut self, ui: &Ui, info: &CompositionInfo) {
        // Otherwise the arrow keys also go to another button.
        if let Some(focused) = ui.memory(|memory| memory.focused()) {
            let filter = EventFilter {
                horizontal_arrows: true,
                ..EventFilter::default()
            };
            ui.memory_mut(|memory| memory.set_focus_lock_filter(focused, filter));
        }
        let now = ui.input(|input| input.time);
        let pressed =
            |key| ui.input_mut(|input| input.count_and_consume_key(Modifiers::NONE, key)) as i64;
        // Holding the key down doesn't start and stop the video again and again.
        let is_repeated = ui.input(|input| {
            let is_first = |event: &egui::Event| {
                matches!(
                    event,
                    egui::Event::Key {
                        key: Key::Space,
                        pressed: true,
                        repeat: false,
                        ..
                    }
                )
            };
            !input.events.iter().any(is_first)
        });
        // Holding it down switches the sound only if it is pressed an odd number of times.
        if pressed(Key::M) % 2 == 1 {
            self.is_muted = !self.is_muted;
        }
        if pressed(Key::Space) > 0 && !is_repeated {
            self.toggle(now);
        }
        let steps = pressed(Key::ArrowRight) - pressed(Key::ArrowLeft);
        if steps != 0 {
            self.playback.step(steps, info.duration_in_frames);
        }
        if pressed(Key::Home) > 0 {
            self.seek(0, now);
        }
        if pressed(Key::End) > 0 {
            self.seek(info.duration_in_frames - 1, now);
        }
    }

    fn seek(&mut self, frame: u32, now: f64) {
        self.playback.seek(frame, now);
        self.dropped = 0;
    }

    fn toggle(&mut self, now: f64) {
        self.playback.toggle(now);
        self.dropped = 0;
    }

    /// Moves on with the clock, and takes the frame for the new time if it is ready.
    fn advance(&mut self, ui: &Ui, info: &CompositionInfo) {
        let duration = info.duration_in_frames;
        let before = self.playback.frame();
        let now = ui.input(|input| input.time);
        let position = self.playback.update(now, info.fps, duration);
        self.sound = self.session.sound(&info.id);
        let second = self.playback.seconds(now);
        let second = second.filter(|_| !self.is_muted && !self.is_held);
        let samples = self.sound.clone().unwrap_or_default();
        self.speaker.follow(samples, second);
        let played = self.playback.played();
        let old = self.shown.take().filter(|old| old.composition == info.id);
        let old_frame = old.as_ref().map(|old| old.key.1);
        let found = self.session.show(&info.id, position, played, old_frame);
        if played.is_some() {
            ui.request_repaint();
            self.dropped += found.as_ref().map_or(0, |found| found.missed);
            if position < before {
                // It started again.
                self.dropped = 0;
            }
        }
        self.shown = match found.and_then(|found| found.ready) {
            Some(ready) if old.as_ref().is_none_or(|old| old.key != ready.key) => {
                Some(show_frame(ui, &info.id, old, ready))
            }
            _ => old,
        };
    }

    /// The list of compositions, and what draws them.
    fn side(&mut self, ui: &mut Ui, status: &Status) {
        Panel::bottom("drawing")
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::NONE)
            .show(ui, |ui| {
                let (text, color) = match &status.drawing {
                    Drawing::Gpu(name) => (name.to_string(), DIM),
                    Drawing::Processor(None) => ("Drawing on the processor".to_string(), DIM),
                    Drawing::Processor(Some(reason)) => (
                        format!("Drawing on the processor, which is slower: {reason}"),
                        WARNING,
                    ),
                };
                ui.label(RichText::new(text).small().color(color));
                if let Some(error) = &self.watch_error {
                    let text = format!("Changed files aren't noticed ({error}). F5 loads them.");
                    ui.label(RichText::new(text).small().color(WARNING));
                }
            });
        ui.label(RichText::new("Compositions").small().color(DIM));
        ui.add_space(4.0);
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for info in status.compositions.iter() {
                let is_on = info.id == self.composition;
                if composition_row(ui, info, is_on).clicked() {
                    self.choose(&info.id);
                    ui.request_repaint();
                }
            }
        });
    }

    fn controls(&mut self, ui: &mut Ui, info: &CompositionInfo, messages: usize) {
        let now = ui.input(|input| input.time);
        let duration = info.duration_in_frames;
        let frame = self.playback.frame();
        ui.horizontal(|ui| {
            let is_playing = self.playback.is_playing();
            let (name, icon) = match is_playing {
                true => ("Pause", Icon::Pause),
                false => ("Play", Icon::Play),
            };
            if icon_button(ui, name, "Space", icon).clicked() {
                self.toggle(now);
                ui.request_repaint();
            }
            if icon_button(ui, "Previous frame", "Left arrow", Icon::Back).clicked() {
                self.playback.step(-1, duration);
            }
            if icon_button(ui, "Next frame", "Right arrow", Icon::Forward).clicked() {
                self.playback.step(1, duration);
            }
            ui.add_space(8.0);
            let last = duration - 1;
            ui.monospace(format!(
                "{frame:>width$} / {last}",
                width = last.to_string().len()
            ));
            ui.add_space(8.0);
            let times = [frame, last].map(|frame| timecode(frame, info.fps));
            ui.label(RichText::new(times.join(" / ")).monospace().color(DIM));
            if self.dropped > 0 {
                ui.add_space(8.0);
                let text = format!("{} dropped", self.dropped);
                let label = ui.label(RichText::new(text).color(WARNING));
                label.on_hover_text(
                    "Frames that weren't drawn in time. The export doesn't leave out any.",
                );
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let is_open = self.messages == Some(true);
                let text = match messages {
                    0 => "Messages".to_string(),
                    count => format!("Messages ({count})"),
                };
                if ui.selectable_label(is_open, text).clicked() {
                    self.messages = Some(!is_open);
                }
                if matches!(self.sound, Ok(Some(_))) {
                    ui.add_space(8.0);
                    let (name, icon) = match self.is_muted {
                        true => ("Unmute", Icon::Muted),
                        false => ("Mute", Icon::Sound),
                    };
                    if icon_button(ui, name, "M", icon).clicked() {
                        self.is_muted = !self.is_muted;
                        ui.request_repaint();
                    }
                }
            });
        });
        ui.add_space(4.0);
        let (chosen, is_held) = scrubber(ui, frame, duration);
        self.is_held = is_held;
        if let Some(frame) = chosen {
            self.seek(frame, now);
            ui.request_repaint();
        }
    }

    /// The video, and what is wrong with it.
    fn stage(&self, ui: &mut Ui, info: Option<&CompositionInfo>, status: &Status) {
        let area = ui.max_rect().shrink(16.0);
        let frame_error = self.shown.as_ref().and_then(|shown| shown.error.clone());
        let error = match (&status.error, frame_error, &self.shown) {
            (Some(error), ..) => Some(("The project can't be loaded".to_string(), error.clone())),
            (None, Some(error), Some(shown)) => {
                Some((format!("Frame {} can't be drawn", shown.key.1), error))
            }
            _ => None,
        };
        if let Some(info) = info {
            let texture = self.shown.as_ref().and_then(|shown| shown.texture.as_ref());
            let size = match texture {
                // While the new one is drawn, the old one keeps its shape.
                Some(texture) => texture.resolution_vec2(),
                None => vec2(info.width as f32, info.height as f32),
            };
            let scale = (area.width() / size.x).min(area.height() / size.y).max(0.0);
            let rect = Rect::from_center_size(area.center(), size * scale);
            ui.painter().rect_filled(rect, 0.0, Color32::BLACK);
            if let Some(texture) = texture {
                let all = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
                let tint = Color32::from_gray(if error.is_some() { 90 } else { 255 });
                ui.painter().image(texture.id(), rect, all, tint);
            }
        } else if error.is_none() {
            let font = TextStyle::Body.resolve(ui.style());
            let text = "Loading the project…";
            ui.painter()
                .text(area.center(), Align2::CENTER_CENTER, text, font, DIM);
        }
        if let Some((title, text)) = error {
            show_error(ui, area, &title, &text);
        }
    }

    fn message_lines(&self, status: &Status) -> Vec<Message> {
        let logs = status
            .logs
            .iter()
            .chain(self.shown.iter().flat_map(|s| s.logs.iter()));
        let logs = logs.map(|log| {
            let place = log.source.as_ref().map(ToString::to_string);
            match log.level {
                LogLevel::Log => ("log", DIM, place, log.text.clone()),
                LogLevel::Warn => ("warn", WARNING, place, log.text.clone()),
                LogLevel::Error => ("error", ERROR, place, log.text.clone()),
            }
        });
        let warnings = status.warnings.iter().map(|warning| {
            let place = warning.source.as_ref().map(ToString::to_string);
            match warning.hint {
                true => ("hint", DIM, place, warning.message.clone()),
                false => ("warning", WARNING, place, warning.message.clone()),
            }
        });
        let sound_error = self.sound.as_ref().err().cloned();
        let sound_error = sound_error.or(self.speaker.error()).map(|error| {
            let text = format!("nothing can be heard: {error}");
            ("sound", WARNING, None, text)
        });
        warnings.chain(sound_error).chain(logs).collect()
    }
}

/// What kind of message it is, its colour, where it is from, and its text.
type Message = (&'static str, Color32, Option<String>, String);

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        self.show(ui);
    }
}

/// Puts a new frame in the window. If it couldn't be drawn, the picture of the old one stays.
fn show_frame(ui: &Ui, composition: &str, old: Option<Shown>, ready: Ready) -> Shown {
    let mut texture = old.and_then(|old| old.texture);
    let error = match ready.picture.image {
        Ok(image) => {
            match &mut texture {
                Some(texture) => texture.set(image, TextureOptions::LINEAR),
                None => texture = Some(ui.load_texture("frame", image, TextureOptions::LINEAR)),
            }
            None
        }
        Err(error) => Some(error),
    };
    Shown {
        composition: composition.to_string(),
        key: ready.key,
        texture,
        error,
        logs: ready.picture.logs,
    }
}

fn composition_row(ui: &mut Ui, info: &CompositionInfo, is_on: bool) -> Response {
    let size = vec2(ui.available_width(), 40.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::selected(egui::Role::Button, true, is_on, &info.id));
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    if is_on || response.hovered() {
        painter.rect_filled(rect, 5.0, RAISED);
    }
    if is_on {
        let mark = Rect::from_min_size(rect.min + vec2(0.0, 8.0), vec2(3.0, 24.0));
        painter.rect_filled(mark, 1.5, ACCENT);
    }
    focus_ring(ui, &response);
    let seconds = f64::from(info.duration_in_frames) / info.fps;
    let details = format!(
        "{}×{} · {} fps · {} s",
        info.width,
        info.height,
        info.fps,
        (seconds * 100.0).round() / 100.0
    );
    let left = rect.left() + 12.0;
    let body = TextStyle::Body.resolve(ui.style());
    let small = TextStyle::Small.resolve(ui.style());
    painter.text(
        pos2(left, rect.top() + 6.0),
        Align2::LEFT_TOP,
        &info.id,
        body,
        TEXT,
    );
    painter.text(
        pos2(left, rect.bottom() - 5.0),
        Align2::LEFT_BOTTOM,
        details,
        small,
        DIM,
    );
    response
}

#[derive(Clone, Copy)]
enum Icon {
    Play,
    Pause,
    Back,
    Forward,
    Sound,
    Muted,
}

/// A button with a picture. Its name is for screen readers and, with its key, for the hint.
fn icon_button(ui: &mut Ui, name: &str, key: &str, icon: Icon) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(egui::Role::Button, true, name));
    let painter = ui.painter();
    if response.hovered() || matches!(icon, Icon::Play | Icon::Pause) {
        painter.rect_filled(rect, 5.0, RAISED);
    }
    focus_ring(ui, &response);
    let color = if response.hovered() { ACCENT } else { TEXT };
    let at = |x: f32, y: f32| rect.center() + vec2(x, y);
    let triangle = |tip: f32, base: f32| {
        let points = vec![at(tip, 0.0), at(base, 6.0), at(base, -6.0)];
        painter.add(egui::Shape::convex_polygon(points, color, Stroke::NONE));
    };
    let bar = |x: f32, width: f32| {
        let bar = Rect::from_center_size(at(x, 0.0), vec2(width, 12.0));
        painter.rect_filled(bar, 0.5, color);
    };
    match icon {
        Icon::Play => triangle(6.5, -4.0),
        Icon::Pause => {
            bar(-3.0, 3.5);
            bar(3.0, 3.5);
        }
        Icon::Back => {
            triangle(-5.0, 2.5);
            bar(4.5, 2.0);
        }
        Icon::Forward => {
            triangle(5.0, -2.5);
            bar(-4.5, 2.0);
        }
        Icon::Sound | Icon::Muted => {
            // The magnet and the horn, and either waves or a cross in front of them.
            let magnet = Rect::from_min_max(at(-8.0, -2.5), at(-4.0, 2.5));
            painter.rect_filled(magnet, 0.5, color);
            let horn = vec![at(-5.0, -2.5), at(0.0, -6.5), at(0.0, 6.5), at(-5.0, 2.5)];
            painter.add(egui::Shape::convex_polygon(horn, color, Stroke::NONE));
            let stroke = Stroke::new(1.5, color);
            if matches!(icon, Icon::Muted) {
                painter.line_segment([at(3.0, -2.5), at(8.0, 2.5)], stroke);
                painter.line_segment([at(3.0, 2.5), at(8.0, -2.5)], stroke);
            } else {
                for radius in [3.5, 7.0] {
                    let wave = (-4..=4).map(|i| {
                        let angle = i as f32 * 0.2;
                        at(0.5 + radius * angle.cos(), radius * angle.sin())
                    });
                    painter.add(egui::Shape::line(wave.collect(), stroke));
                }
            }
        }
    }
    response.on_hover_text(format!("{name} ({key})"))
}

/// The timeline. Returns the frame that the pointer chose, and whether it holds the timeline.
fn scrubber(ui: &mut Ui, frame: u32, duration: u32) -> (Option<u32>, bool) {
    let size = vec2(ui.available_width(), 20.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
    response.widget_info(|| WidgetInfo::slider(true, f64::from(frame), "Frame"));
    let track = rect.shrink2(vec2(7.0, 8.0));
    let last = duration - 1;
    let share = if last == 0 {
        0.0
    } else {
        frame as f32 / last as f32
    };
    let head = pos2(track.left() + track.width() * share, track.center().y);
    let painter = ui.painter();
    painter.rect_filled(track, 2.0, LINE);
    painter.rect_filled(track.with_max_x(head.x), 2.0, ACCENT);
    let radius = if response.hovered() || response.dragged() {
        7.0
    } else {
        6.0
    };
    painter.circle_filled(head, radius, ACCENT);
    focus_ring(ui, &response);

    let is_held = response.is_pointer_button_down_on();
    let pointer = response.interact_pointer_pos().filter(|_| is_held);
    let chosen = pointer.map(|pointer| {
        let share = ((pointer.x - track.left()) / track.width()).clamp(0.0, 1.0);
        (f64::from(share) * f64::from(last)).round() as u32
    });
    (chosen.filter(|chosen| *chosen != frame), is_held)
}

fn focus_ring(ui: &Ui, response: &Response) {
    if response.has_focus() {
        let stroke = Stroke::new(1.0, ACCENT);
        ui.painter()
            .rect_stroke(response.rect, 5.0, stroke, StrokeKind::Inside);
    }
}

fn show_messages(ui: &mut Ui, messages: &[Message]) {
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        if messages.is_empty() {
            let text = "Nothing to report. What console.log prints appears here.";
            ui.label(RichText::new(text).color(DIM));
        }
        for (kind, color, place, text) in messages {
            ui.horizontal_top(|ui| {
                ui.label(
                    RichText::new(format!("{kind:>7}"))
                        .monospace()
                        .color(*color),
                );
                let mut line = egui::text::LayoutJob::default();
                let font = TextStyle::Monospace.resolve(ui.style());
                let format = |color| egui::TextFormat::simple(font.clone(), color);
                if let Some(place) = place {
                    line.append(&format!("{place}  "), 0.0, format(DIM));
                }
                line.append(text, 0.0, format(TEXT));
                ui.add(Label::new(line).wrap());
            });
        }
    });
}

/// Shows an error over the lower part of the video.
fn show_error(ui: &Ui, area: Rect, title: &str, text: &str) {
    Area::new(ui.scope_id().with("error"))
        .pivot(Align2::CENTER_BOTTOM)
        .fixed_pos(area.center_bottom())
        .constrain(false)
        .show(ui.ctx(), |ui| {
            let frame = Frame::new()
                .fill(ERROR_PANEL)
                .stroke(Stroke::new(1.0, ERROR.gamma_multiply(0.6)))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::same(14));
            frame.show(ui, |ui| {
                ui.set_width((area.width() - 28.0).clamp(0.0, 900.0));
                ui.label(RichText::new(title).heading().color(ERROR));
                ui.add_space(4.0);
                ScrollArea::vertical()
                    .max_height((area.height() * 0.6).max(40.0))
                    .show(ui, |ui| {
                        ui.add(Label::new(RichText::new(text).monospace()).wrap())
                    });
            });
        });
}

#[cfg(test)]
mod tests {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    use super::*;
    use crate::testing::{TWO, TestProject, wait_for, with_sound};

    /// A window whose clock moves by a tenth of a second at each step, as the test projects
    /// have 10 frames per second.
    fn open(project: &TestProject) -> Harness<'static, App> {
        let source = project.source();
        Harness::builder()
            .with_size(vec2(900.0, 600.0))
            .with_step_dt(0.1)
            .build_eframe(|window| App::new(&window.egui_ctx, source).unwrap())
    }

    /// Goes on until the frame at the current position is in the window.
    fn wait_for_frame(window: &mut Harness<'_, App>, id: &str, frame: u32) {
        wait_for("frame in the window", || {
            window.step();
            let shown = window.state().shown.as_ref()?;
            (shown.composition == id && shown.key.1 == frame).then_some(())
        });
    }

    fn wait_for_text(window: &mut Harness<'_, App>, text: &str) {
        wait_for(text, || {
            window.step();
            window.query_by_label_contains(text).map(drop)
        });
    }

    #[test]
    fn the_first_composition_is_on_and_others_can_be_chosen() {
        let project = TestProject::new(TWO);
        let mut window = open(&project);
        wait_for_frame(&mut window, "First", 0);
        window.get_by_label("0 / 9");
        window.key_press(Key::End);
        wait_for_frame(&mut window, "First", 9);
        window.get_by_label("Second").click();
        wait_for_frame(&mut window, "Second", 0);
        window.get_by_label("0 / 4");
        window.get_by_label("00:00.00 / 00:00.40");
    }

    #[test]
    fn keys_and_buttons_move_through_the_video() {
        let project = TestProject::new(TWO);
        let mut window = open(&project);
        wait_for_frame(&mut window, "First", 0);
        for (key, frame) in [
            (Key::ArrowRight, 1),
            (Key::ArrowRight, 2),
            (Key::ArrowLeft, 1),
            (Key::End, 9),
            (Key::ArrowRight, 9),
            (Key::Home, 0),
            (Key::ArrowLeft, 0),
        ] {
            window.key_press(key);
            window.step();
            wait_for_frame(&mut window, "First", frame);
        }
        for (button, frame) in [("Next frame", 1), ("Next frame", 2), ("Previous frame", 1)] {
            window.get_by_label(button).click();
            window.step();
            wait_for_frame(&mut window, "First", frame);
        }
    }

    #[test]
    fn the_video_plays_with_the_clock_and_starts_again() {
        let project = TestProject::new(TWO);
        let mut window = open(&project);
        wait_for_frame(&mut window, "First", 0);
        window.key_press(Key::Space);
        window.step();
        window.get_by_label("Pause");
        let start = window.state().playback.frame();
        window.run_steps(7);
        assert_eq!(window.state().playback.frame(), (start + 7) % 10);
        window.run_steps(6);
        assert_eq!(window.state().playback.frame(), (start + 13) % 10);
        window.get_by_label("Pause").click();
        window.step();
        window.step();
        let stopped = window.state().playback.frame();
        window.run_steps(5);
        assert_eq!(window.state().playback.frame(), stopped);
        window.get_by_label("Play");
        wait_for_frame(&mut window, "First", stopped);
    }

    #[test]
    fn frames_that_are_not_ready_in_time_are_counted() {
        // Frame 2 takes longer than the test.
        let project = TestProject::new(&TWO.replace(
            "  return <Fill",
            "  while (useCurrentFrame() === 2) {}\n  return <Fill",
        ));
        let mut window = open(&project);
        // Before that, there is no video to move in.
        wait_for_frame(&mut window, "First", 0);
        for frame in [3, 4, 5, 6, 7, 8, 9, 1, 0] {
            window.state_mut().playback.seek(frame, 0.0);
            wait_for_frame(&mut window, "First", frame);
        }
        window.key_press(Key::Space);
        window.run_steps(6);
        assert!(window.state().playback.frame() > 3);
        assert_eq!(window.state().dropped, 1);
        window.get_by_label("1 dropped");
        // Going somewhere else isn't a dropped frame, and neither is starting again.
        window.key_press(Key::Home);
        window.step();
        assert_eq!(window.state().dropped, 0);
        window.state_mut().dropped = 4;
        window.key_press(Key::Space);
        window.step();
        window.key_press(Key::Space);
        window.step();
        assert_eq!(window.state().dropped, 0);
    }

    #[test]
    fn frames_that_the_display_leaves_out_are_not_dropped() {
        let project = TestProject::new(TWO);
        let source = project.source();
        // It shows 5 pictures per second, and the video has 10.
        let mut window = Harness::builder()
            .with_size(vec2(900.0, 600.0))
            .with_step_dt(0.2)
            .build_eframe(|window| App::new(&window.egui_ctx, source).unwrap());
        wait_for_frame(&mut window, "First", 0);
        for frame in (0..10).rev() {
            window.state_mut().playback.seek(frame, 0.0);
            wait_for_frame(&mut window, "First", frame);
        }
        window.key_press(Key::Space);
        window.run_steps(3);
        assert!(window.state().playback.frame() >= 4);
        assert_eq!(window.state().dropped, 0);
    }

    #[test]
    fn a_video_that_was_saved_while_it_plays_goes_on() {
        let project = TestProject::new(TWO);
        let mut window = open(&project);
        wait_for_frame(&mut window, "First", 0);
        window.key_press(Key::Space);
        // Three rounds and a bit.
        window.run_steps(33);
        let frame = window.state().playback.frame();
        project.save(&TWO.replace("durationInFrames={10}", "durationInFrames={9}"));
        wait_for("new version", || {
            // The window's clock stands still in the meantime.
            let status = window.state().session.status();
            (status.compositions[0].duration_in_frames == 9).then_some(())
        });
        window.step();
        assert_eq!(window.state().playback.frame(), (frame + 1) % 9);
        assert!(window.state().playback.is_playing());
    }

    #[test]
    fn f5_loads_a_project_that_was_broken_from_the_start() {
        let project = TestProject::new("export default 1 +;");
        let mut window = open(&project);
        wait_for_text(&mut window, "The project can't be loaded");
        // As in a folder that doesn't report changes.
        window.state_mut()._watcher = None;
        project.save(TWO);
        window.key_press(Key::F5);
        wait_for_frame(&mut window, "First", 0);
    }

    #[test]
    fn arrow_keys_only_move_through_the_video() {
        let project = TestProject::new(TWO);
        let mut window = open(&project);
        wait_for_frame(&mut window, "First", 0);
        window.key_press(Key::Tab);
        window.run_steps(2);
        let focused = |window: &Harness<'_, App>| window.ctx.memory(|memory| memory.focused());
        let before = focused(&window);
        assert!(before.is_some());
        window.key_press(Key::ArrowRight);
        window.run_steps(2);
        assert_eq!(window.state().playback.frame(), 1);
        assert_eq!(focused(&window), before);
    }

    #[test]
    #[ignore = "needs FFmpeg"]
    fn the_sound_can_be_switched_off() {
        let project = TestProject::new(&with_sound(""));
        project.save_sound(1);
        let mut window = open(&project);
        wait_for_frame(&mut window, "First", 0);
        wait_for("button", || {
            window.step();
            window.query_by_label("Mute").map(drop)
        });
        window.key_press(Key::M);
        window.step();
        window.get_by_label("Unmute").click();
        window.step();
        window.step();
        assert!(!window.state().is_muted);
        window.get_by_label("Mute");
        // The other video has no sound.
        window.get_by_label("Second").click();
        wait_for_frame(&mut window, "Second", 0);
        assert!(window.query_by_label("Mute").is_none());
    }

    #[test]
    fn dragging_on_the_timeline_goes_to_a_frame() {
        let project = TestProject::new(TWO);
        let mut window = open(&project);
        wait_for_frame(&mut window, "First", 0);
        let timeline = window.get_by_label("Frame").rect();
        for (share, frame) in [(1.0, 9), (0.0, 0), (0.5, 5)] {
            let x = timeline.left() + timeline.width() * share;
            window.drag_at(pos2(
                x.clamp(timeline.left() + 1.0, timeline.right() - 1.0),
                timeline.center().y,
            ));
            window.step();
            wait_for_frame(&mut window, "First", frame);
        }
        window.drop_at(timeline.center());
        window.step();
        wait_for_frame(&mut window, "First", 5);
    }

    #[test]
    fn a_saved_file_shows_and_the_place_in_the_video_stays() {
        let project = TestProject::new(TWO);
        let mut window = open(&project);
        wait_for_frame(&mut window, "First", 0);
        window.key_press(Key::ArrowRight);
        window.step();
        wait_for_frame(&mut window, "First", 1);

        project.save(&TWO.replace("export default", "export defalt"));
        wait_for_text(&mut window, "The project can't be loaded");
        window.get_by_label_contains("src/index.tsx");
        assert_eq!(window.state().shown.as_ref().unwrap().key.1, 1);

        project.save(&TWO.replace("durationInFrames={10}", "durationInFrames={7}"));
        wait_for_text(&mut window, "1 / 6");
        assert!(
            window
                .query_by_label("The project can't be loaded")
                .is_none()
        );
        wait_for_frame(&mut window, "First", 1);

        // The composition that is on is gone, so the first one is.
        project.save(&TWO.replace("\"First\"", "\"Other\""));
        wait_for_frame(&mut window, "Other", 0);
    }

    #[test]
    fn errors_of_a_frame_and_messages_are_shown() {
        let project = TestProject::new(&TWO.replace(
            "  return <Fill",
            r#"
              const frame = useCurrentFrame();
              if (frame === 1) throw new Error("not one");
              if (frame > 1) console.warn("frame is", frame);
              return <Fill"#,
        ));
        let mut window = open(&project);
        wait_for_frame(&mut window, "First", 0);
        assert_eq!(window.state().messages, None);
        window.key_press(Key::ArrowRight);
        window.step();
        wait_for_frame(&mut window, "First", 1);
        window.step();
        window.get_by_label("Frame 1 can't be drawn");
        // The last good picture is still there.
        assert!(window.state().shown.as_ref().unwrap().texture.is_some());
        window.get_by_label_contains("not one");
        window.key_press(Key::ArrowRight);
        window.step();
        wait_for_frame(&mut window, "First", 2);
        window.step();
        assert!(window.query_by_label("Frame 1 can't be drawn").is_none());
        window.get_by_label_contains("frame is 2");
        window.get_by_label("Messages (1)").click();
        window.step();
        window.step();
        assert!(window.query_by_label_contains("frame is 2").is_none());
    }
}
