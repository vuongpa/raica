use gpui::{
    AnyView, App, AppContext as _, Bounds, Entity, Pixels, Render, SharedString, Task,
    TitlebarOptions, Window, WindowBounds, WindowDecorations, WindowHandle, WindowOptions, point,
    size as extent,
};
use gpui_base::Root;

use crate::{
    code_editor, focus, fonts,
    labels::Labels,
    layers::Layers,
    menu_view, table,
    theme::{Appearance, Theme, size},
    tree,
    window_frame::WindowFrame,
};

pub fn init(appearance: Appearance, cx: &mut App) -> gpui::Result<()> {
    gpui_base::init(cx);
    fonts::install(cx)?;
    Theme::install(appearance, cx);
    cx.set_global(Labels::default());
    Root::register_plugin(cx, Layers::new);
    Root::register_plugin(cx, WindowFrame::new);
    menu_view::init(cx);
    focus::init(cx);
    code_editor::init(cx);
    tree::init(cx);
    table::init(cx);
    Ok(())
}

pub fn window_options(
    app_id: impl Into<String>,
    title: impl Into<SharedString>,
    bounds: Bounds<Pixels>,
) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some(title.into()),
            appears_transparent: true,
            traffic_light_position: Some(point(
                size::TRAFFIC_LIGHT_INSET,
                size::TRAFFIC_LIGHT_INSET,
            )),
        }),
        window_decorations: Some(WindowDecorations::Client),
        app_id: Some(app_id.into()),
        window_min_size: Some(extent(size::WINDOW_MIN_WIDTH, size::WINDOW_MIN_HEIGHT)),
        ..Default::default()
    }
}

pub fn open_window<V: Render>(
    options: WindowOptions,
    cx: &mut App,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
) -> Task<gpui::Result<WindowHandle<Root>>> {
    cx.open_window(options, |window, cx| {
        let view: AnyView = build(window, cx).into();
        cx.new(|cx| Root::new(view, window, cx))
    })
}
