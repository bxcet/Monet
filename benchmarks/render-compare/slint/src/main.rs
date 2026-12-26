#![windows_subsystem = "windows"]
#[path = "../../common/scene.rs"]
mod s;

slint::slint! {
    component Btn inherits Rectangle {
        width: 40px; height: 40px; y: 8px;
        border-radius: 12px;
        background: #36343B;
        Rectangle {
            border-radius: 12px;
            background: touch.has-hover ? #ffffff14 : transparent;
        }
        touch := TouchArea {}
    }
    component Label inherits Text {
        y: 0; height: 56px;
        vertical-alignment: center;
        font-size: 14px;
        color: #E6E0E9;
    }
    export component Bar inherits Window {
        in property <bool> grown;
        width: 2560px; height: 56px;
        no-frame: true;
        always-on-top: true;
        background: #1D1B20;
        default-font-family: "Segoe UI";
        for i in 12: Btn { x: 120px + i * 48px; }
        Rectangle { x: 900px; y: 8px; width: 360px; height: 40px; border-radius: 20px; background: #4F378B; }
        Rectangle {
            x: 1900px; y: 8px; height: 40px; border-radius: 20px; background: #36343B;
            width: root.grown ? 280px : 120px;
            animate width { duration: 2s; easing: ease-out; }
        }
        Label { x: 24px; text: "Monet"; }
        Label { x: 924px; text: "Now playing: Midnight City – M83"; }
        Label { x: 1924px; text: "Weather 7°"; }
        Label { x: 2300px; text: "Battery 72%"; }
        Label { x: 2410px; text: "14:32"; }
        Label { x: 2464px; text: "Sat 26 Dec"; }
    }
}

fn main() -> Result<(), slint::PlatformError> {
    std::thread::spawn(|| {
        std::thread::sleep(s::lifetime());
        std::process::exit(0);
    });
    let bar = Bar::new()?;
    bar.window().set_position(slint::PhysicalPosition::new(0, 0));
    let weak = bar.as_weak();
    slint::Timer::single_shot(std::time::Duration::from_millis(50), move || {
        if let Some(bar) = weak.upgrade() {
            bar.set_grown(true);
        }
    });
    bar.run()
}
