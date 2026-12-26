#![windows_subsystem = "windows"]
#[path = "../../common/scene.rs"]
mod s;

use std::time::Instant;
use iced::widget::{button, container, pin, space, text, Stack};
use iced::{window, Background, Border, Color, Element, Point, Size, Subscription, Task, Theme};

fn rgb(c: [u8; 3]) -> Color {
    Color::from_rgb8(c[0], c[1], c[2])
}

struct App {
    start: Instant,
    now: Instant,
}

#[derive(Debug, Clone)]
enum Message {
    Frame(Instant),
    Press,
}

fn update(app: &mut App, message: Message) -> Task<Message> {
    if let Message::Frame(now) = message {
        app.now = now;
    }
    Task::none()
}

// Redraw ticks only while the widget animates; afterwards the app is event driven.
fn subscription(app: &App) -> Subscription<Message> {
    if app.now.duration_since(app.start) < s::ANIM {
        window::frames().map(Message::Frame)
    } else {
        Subscription::none()
    }
}

fn block<'a>((x, y, w, h, r): s::R, color: [u8; 3]) -> Element<'a, Message> {
    pin(container(space()).width(w).height(h).style(move |_: &Theme| container::Style {
        background: Some(Background::Color(rgb(color))),
        border: Border { radius: r.into(), ..Border::default() },
        ..Default::default()
    }))
    .x(x)
    .y(y)
    .into()
}

fn view(app: &App) -> Element<'_, Message> {
    let mut layers = Stack::new().width(s::W).height(s::H);
    for i in 0..s::BUTTONS {
        let (x, y, w, h, r) = s::button(i);
        let b = button(space()).width(w).height(h).on_press(Message::Press).style(move |_: &Theme, status| {
            let base = rgb(s::SURFACE);
            let a = if matches!(status, button::Status::Hovered | button::Status::Pressed) { s::HOVER_ALPHA } else { 0.0 };
            let mix = |c: f32| c + (1.0 - c) * a;
            button::Style {
                background: Some(Background::Color(Color::from_rgb(mix(base.r), mix(base.g), mix(base.b)))),
                border: Border { radius: r.into(), ..Border::default() },
                ..Default::default()
            }
        });
        layers = layers.push(pin(b).x(x).y(y));
    }
    layers = layers.push(block(s::PILL, s::PRIMARY));
    layers = layers.push(block(s::widget(app.now.duration_since(app.start)), s::SURFACE));
    for (label, x) in s::LABELS {
        layers = layers.push(pin(text(label).size(s::FONT_SIZE).color(rgb(s::ON))).x(x).y(s::H / 2.0 - 9.0));
    }
    layers.into()
}

fn main() -> iced::Result {
    std::thread::spawn(|| {
        std::thread::sleep(s::lifetime());
        std::process::exit(0);
    });
    iced::application(
        || {
            let now = Instant::now();
            App { start: now, now }
        },
        update,
        view,
    )
    .subscription(subscription)
    .style(|_, _| iced::theme::Style { background_color: rgb(s::BG), text_color: rgb(s::ON) })
    .default_font(iced::Font::with_name("Segoe UI"))
    .window(window::Settings {
        size: Size::new(s::W, s::H),
        position: window::Position::Specific(Point::ORIGIN),
        decorations: false,
        resizable: false,
        level: window::Level::AlwaysOnTop,
        ..Default::default()
    })
    .run()
}
