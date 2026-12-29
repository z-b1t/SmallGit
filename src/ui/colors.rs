use super::*;

pub(super) struct Colors {
    pub dark: bool,
    pub background: Color,
    pub panel: Color,
    pub line: Color,
    pub hover: Color,
    pub ink: Color,
    pub blue: Color,
    pub muted: Color,
    pub select: Color,
    pub teal: Color,
    pub violet: Color,
    pub red: Color,
    pub header: Color,
    pub bar: Color,
    pub border: Color,
    pub edge: Color,
    pub surface: Color,
    pub divider: Color,
    pub code: Color,
    pub gutter: Color,
    pub addition: Color,
    pub deletion: Color,
}

impl Colors {
    pub fn shade(&self, light: u32, dark: u32) -> Color {
        Color::hex(match self.dark {
            true => dark,
            false => light,
        })
    }
}

pub(super) fn colors(ui: &Ui<'_>) -> &'static Colors {
    match ui.theme().is_dark() {
        true => &DARK,
        false => &LIGHT,
    }
}

pub(super) const LIGHT: Colors = Colors {
    dark: false,
    background: Color::hex(0xffffff),
    panel: Color::hex(0xf5f7fa),
    line: Color::hex(0xd7dfe9),
    hover: Color::hex(0xe8f1ff),
    ink: Color::hex(0x192e4d),
    blue: Color::hex(0x155ec1),
    muted: Color::hex(0x566882),
    select: Color::hex(0x2079dd),
    teal: Color::hex(0x008369),
    violet: Color::hex(0x7653c9),
    red: Color::hex(0xbf3942),
    header: Color::hex(0x0b489f),
    bar: Color::hex(0xf5f5f5),
    border: Color::hex(0xd0d0d0),
    edge: Color::hex(0xb4bfcc),
    surface: Color::hex(0xf0f2f5),
    divider: Color::hex(0xcccccc),
    code: Color::hex(0x333333),
    gutter: Color::hex(0x999999),
    addition: Color::hex(0xddffdd),
    deletion: Color::hex(0xfee8e9),
};

pub(super) const DARK: Colors = Colors {
    dark: true,
    background: Color::hex(0x181e28),
    panel: Color::hex(0x202938),
    line: Color::hex(0x37465b),
    hover: Color::hex(0x293e5a),
    ink: Color::hex(0xe2eaf8),
    blue: Color::hex(0x80baff),
    muted: Color::hex(0xaabbd1),
    select: Color::hex(0x205faf),
    teal: Color::hex(0x5fd9b6),
    violet: Color::hex(0xbf9fff),
    red: Color::hex(0xff919c),
    header: Color::hex(0x103667),
    bar: Color::hex(0x232e3d),
    border: Color::hex(0x405169),
    edge: Color::hex(0x53647b),
    surface: Color::hex(0x242f40),
    divider: Color::hex(0x3c4b5e),
    code: Color::hex(0xe0e7f0),
    gutter: Color::hex(0x9cacc0),
    addition: Color::hex(0x153d32),
    deletion: Color::hex(0x49292f),
};

pub(super) fn theme(dark: bool) -> Theme {
    let (mut theme, colors) = match dark {
        true => (Theme::dark().compact(), &DARK),
        false => (Theme::light().compact(), &LIGHT),
    };
    theme.background = colors.background;
    theme.foreground = colors.ink;
    theme.border = colors.line;
    theme.accent = colors.blue;
    theme.radius = 3.;
    theme.font_size = 13.;
    theme.font_size_sm = 12.;
    if dark {
        theme.surface = colors.panel;
        theme.muted = colors.hover;
        theme.muted_foreground = colors.muted;
        theme.border_strong = colors.edge;
        theme.accent_hover = Color::hex(0x9acaff);
        theme.accent_active = Color::hex(0x68a7ed);
        theme.accent_foreground = colors.background;
    }
    theme
}
