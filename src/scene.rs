//! Shared drawing and hit testing geometry. Units are 96-DPI logical pixels.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hit {
    Close,
    Back,
    More,
    Done,
    Clear,
    Title,
    Item(usize),
    Remove(usize),
    Dot(usize),
    First,
    Second,
    Undo,
}
#[derive(Clone, Copy, Debug)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}
#[derive(Clone, Debug)]
pub struct Button {
    pub hit: Hit,
    pub label: String,
    pub rect: Rect,
    pub primary: bool,
    pub disabled: bool,
}
#[derive(Clone, Debug)]
pub struct Tile {
    pub index: usize,
    pub name: String,
    pub folder: bool,
    pub selected: bool,
    pub dragging: bool,
    pub x: f32,
    pub y: f32,
    pub scale: f32,
    pub icon_scale: f32,
    pub opacity: f32,
}
#[derive(Clone, Debug)]
pub struct Scene {
    pub title: String,
    pub left: Option<Button>,
    pub right: Option<Button>,
    pub editing: bool,
    pub show_input: bool,
    pub tiles: Vec<Tile>,
    pub screen: usize,
    pub pages: usize,
    pub demo: bool,
    pub message: String,
    pub buttons: Vec<Button>,
    pub hover: Option<Hit>,
    pub focus: Option<Hit>,
    pub busy: bool,
    pub toast: String,
    pub gap: Option<(f32, f32)>,
}
