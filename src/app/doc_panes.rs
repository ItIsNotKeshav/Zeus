//! How a document window is divided: panes beside and above one another, each
//! with its own row of tabs, as in Obsidian or a code editor. A window's
//! [`Node`] is a tree whose leaves are panes and whose branches are splits,
//! so a pane can be split in any direction, and split again.
//!
//! Everything here is plain data. `app::documents` opens, moves and closes
//! what the tabs hold, and `ui::documents` draws them.

use egui::{Rect, Vec2, pos2, vec2};

/// The space between two panes, and around them.
pub const GAP: f32 = crate::ui::chats::CARD_GAP;
/// The narrowest a pane may be, whose toolbar still fits on one row, and the
/// shortest, with its tabs, its toolbar and a few lines to read.
pub const MIN_PANE: Vec2 = vec2(350.0, 240.0);

/// A direction a pane is split in: where the new pane goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Left,
    Right,
    Top,
    Bottom,
}

impl Edge {
    pub const ALL: [Edge; 4] = [Edge::Right, Edge::Left, Edge::Bottom, Edge::Top];

    /// Whether the two panes stand side by side.
    pub fn sideways(self) -> bool {
        matches!(self, Edge::Left | Edge::Right)
    }

    fn first(self) -> bool {
        matches!(self, Edge::Left | Edge::Top)
    }

    /// The half of `rect` on this edge.
    pub fn half(self, rect: Rect) -> Rect {
        let (first, second) = halves(rect, self.sideways(), 0.5, 0.0);
        if self.first() { first } else { second }
    }

    /// `rect` flattened against this edge, where a new pane grows from.
    pub fn sliver(self, rect: Rect) -> Rect {
        match self {
            Edge::Left => Rect::from_min_max(rect.min, pos2(rect.left(), rect.bottom())),
            Edge::Right => Rect::from_min_max(pos2(rect.right(), rect.top()), rect.max),
            Edge::Top => Rect::from_min_max(rect.min, pos2(rect.right(), rect.top())),
            Edge::Bottom => Rect::from_min_max(pos2(rect.left(), rect.bottom()), rect.max),
        }
    }
}

/// A row of tabs and the one on show.
#[derive(Debug)]
pub struct Pane<T> {
    pub id: u64,
    pub tabs: Vec<Tab<T>>,
    /// The number of the tab on show.
    pub active: u64,
}

#[derive(Debug)]
pub struct Tab<T> {
    pub id: u64,
    pub doc: T,
}

impl<T> Pane<T> {
    pub fn new(id: u64, tab: Tab<T>) -> Self {
        Self {
            id,
            active: tab.id,
            tabs: vec![tab],
        }
    }

    pub fn position(&self, tab: u64) -> Option<usize> {
        self.tabs.iter().position(|held| held.id == tab)
    }

    pub fn active_tab(&self) -> Option<&Tab<T>> {
        self.tabs.iter().find(|tab| tab.id == self.active)
    }

    /// The tab `by` places along from the one on show, around the ends.
    pub fn neighbour(&self, by: isize) -> Option<u64> {
        let at = self.position(self.active)? as isize;
        let count = self.tabs.len() as isize;
        self.tabs
            .get((at + by).rem_euclid(count) as usize)
            .map(|tab| tab.id)
    }

    /// Puts `tab` at `index` and shows it.
    pub fn insert(&mut self, index: usize, tab: Tab<T>) {
        self.active = tab.id;
        self.tabs.insert(index.min(self.tabs.len()), tab);
    }

    /// Takes a tab out; one on show gives way to the tab after it, or the
    /// last.
    fn take(&mut self, tab: u64) -> Option<Tab<T>> {
        let at = self.position(tab)?;
        let taken = self.tabs.remove(at);
        if self.active == tab
            && let Some(next) = self.tabs.get(at).or(self.tabs.last())
        {
            self.active = next.id;
        }
        Some(taken)
    }
}

/// Two parts of a window, side by side or one above the other.
#[derive(Debug)]
pub struct Split<T> {
    pub id: u64,
    pub sideways: bool,
    /// How much of the room the first part takes.
    pub ratio: f32,
    pub first: Node<T>,
    pub second: Node<T>,
}

#[derive(Debug)]
pub enum Node<T> {
    Pane(Pane<T>),
    Split(Box<Split<T>>),
}

/// The handle between the two parts of a split.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grip {
    pub split: u64,
    pub sideways: bool,
    /// The gap between the parts.
    pub gap: Rect,
    /// The room both parts share.
    pub area: Rect,
}

/// The two parts of `area`, `gap` apart, the first taking `ratio` of it.
fn halves(area: Rect, sideways: bool, ratio: f32, gap: f32) -> (Rect, Rect) {
    if sideways {
        let first = ((area.width() - gap).max(0.0) * ratio).round();
        (
            Rect::from_min_max(area.min, pos2(area.left() + first, area.bottom())),
            Rect::from_min_max(pos2(area.left() + first + gap, area.top()), area.max),
        )
    } else {
        let first = ((area.height() - gap).max(0.0) * ratio).round();
        (
            Rect::from_min_max(area.min, pos2(area.right(), area.top() + first)),
            Rect::from_min_max(pos2(area.left(), area.top() + first + gap), area.max),
        )
    }
}

impl<T> Split<T> {
    /// `ratio` held so neither part goes under its least size, or shared by
    /// those sizes where the room is too small for both.
    fn held(&self, room: f32, ratio: f32) -> f32 {
        let along = |size: Vec2| if self.sideways { size.x } else { size.y };
        let (first, second) = (along(self.first.least()), along(self.second.least()));
        let room = (room - GAP).max(1.0);
        if first + second >= room {
            first / (first + second)
        } else {
            ratio.clamp(first / room, 1.0 - second / room)
        }
    }
}

impl<T> Node<T> {
    /// A stand-in while a tree is taken apart.
    fn hollow() -> Self {
        Node::Pane(Pane {
            id: 0,
            tabs: Vec::new(),
            active: 0,
        })
    }

    /// Lets go of the empty panes. Returns false when nothing is left.
    pub fn prune(&mut self) -> bool {
        match std::mem::replace(self, Self::hollow()).pruned() {
            Some(rest) => {
                *self = rest;
                true
            }
            None => false,
        }
    }

    pub fn panes(&self) -> Vec<&Pane<T>> {
        match self {
            Node::Pane(pane) => vec![pane],
            Node::Split(split) => {
                let mut panes = split.first.panes();
                panes.extend(split.second.panes());
                panes
            }
        }
    }

    /// Runs `each` on every pane, left to right and top to bottom.
    pub fn for_each(&mut self, each: &mut impl FnMut(&mut Pane<T>)) {
        match self {
            Node::Pane(pane) => each(pane),
            Node::Split(split) => {
                split.first.for_each(each);
                split.second.for_each(each);
            }
        }
    }

    pub fn pane_mut(&mut self, id: u64) -> Option<&mut Pane<T>> {
        match self {
            Node::Pane(pane) => (pane.id == id).then_some(pane),
            Node::Split(split) => {
                let Split { first, second, .. } = &mut **split;
                first.pane_mut(id).or_else(|| second.pane_mut(id))
            }
        }
    }

    /// The least size that shows every pane at [`MIN_PANE`].
    pub fn least(&self) -> Vec2 {
        match self {
            Node::Pane(_) => MIN_PANE,
            Node::Split(split) => {
                let (first, second) = (split.first.least(), split.second.least());
                if split.sideways {
                    vec2(first.x + GAP + second.x, first.y.max(second.y))
                } else {
                    vec2(first.x.max(second.x), first.y + GAP + second.y)
                }
            }
        }
    }

    /// Where each pane goes in `area`, and the handles between them.
    pub fn layout(&self, area: Rect, panes: &mut Vec<(u64, Rect)>, grips: &mut Vec<Grip>) {
        match self {
            Node::Pane(pane) => panes.push((pane.id, area)),
            Node::Split(split) => {
                let room = if split.sideways {
                    area.width()
                } else {
                    area.height()
                };
                let ratio = split.held(room, split.ratio);
                let (first, second) = halves(area, split.sideways, ratio, GAP);
                split.first.layout(first, panes, grips);
                split.second.layout(second, panes, grips);
                let gap = if split.sideways {
                    Rect::from_min_max(first.right_top(), second.left_bottom())
                } else {
                    Rect::from_min_max(first.left_bottom(), second.right_top())
                };
                grips.push(Grip {
                    split: split.id,
                    sideways: split.sideways,
                    gap,
                    area,
                });
            }
        }
    }

    /// Moves the handle of split `id`, whose parts share `room` points, to
    /// `ratio`.
    pub fn set_ratio(&mut self, id: u64, room: f32, ratio: f32) {
        if let Node::Split(split) = self {
            if split.id == id {
                split.ratio = split.held(room, ratio);
            } else {
                split.first.set_ratio(id, room, ratio);
                split.second.set_ratio(id, room, ratio);
            }
        }
    }

    /// Splits pane `at`, the new `pane` going on its `edge`. Hands `pane`
    /// back when there is no pane `at`.
    pub fn split(&mut self, at: u64, edge: Edge, id: u64, pane: Pane<T>) -> Result<(), Pane<T>> {
        match self {
            Node::Pane(held) if held.id == at => {
                let old = std::mem::replace(self, Self::hollow());
                let new = Node::Pane(pane);
                let (first, second) = if edge.first() { (new, old) } else { (old, new) };
                *self = Node::Split(Box::new(Split {
                    id,
                    sideways: edge.sideways(),
                    ratio: 0.5,
                    first,
                    second,
                }));
                Ok(())
            }
            Node::Pane(_) => Err(pane),
            Node::Split(split) => match split.first.split(at, edge, id, pane) {
                Ok(()) => Ok(()),
                Err(pane) => split.second.split(at, edge, id, pane),
            },
        }
    }

    /// Takes a tab out of whichever pane holds it. A pane left empty stays
    /// until [`Self::prune`].
    pub fn take(&mut self, tab: u64) -> Option<Tab<T>> {
        match self {
            Node::Pane(pane) => pane.take(tab),
            Node::Split(split) => {
                let Split { first, second, .. } = &mut **split;
                first.take(tab).or_else(|| second.take(tab))
            }
        }
    }

    /// The tree without its empty panes: what stood beside one takes its
    /// room. `None` when nothing is left.
    fn pruned(self) -> Option<Self> {
        match self {
            Node::Pane(pane) => (!pane.tabs.is_empty()).then_some(Node::Pane(pane)),
            Node::Split(split) => {
                let Split {
                    id,
                    sideways,
                    ratio,
                    first,
                    second,
                } = *split;
                match (first.pruned(), second.pruned()) {
                    (Some(first), Some(second)) => Some(Node::Split(Box::new(Split {
                        id,
                        sideways,
                        ratio,
                        first,
                        second,
                    }))),
                    (first, second) => first.or(second),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(id: u64) -> Tab<()> {
        Tab { id, doc: () }
    }

    fn area() -> Rect {
        Rect::from_min_size(pos2(0.0, 0.0), vec2(1608.0, 1008.0))
    }

    fn places(node: &Node<()>) -> Vec<(u64, Rect)> {
        let (mut panes, mut grips) = (Vec::new(), Vec::new());
        node.layout(area(), &mut panes, &mut grips);
        assert_eq!(grips.len() + 1, panes.len());
        panes
    }

    #[test]
    fn a_pane_splits_in_every_direction_and_again() {
        for edge in Edge::ALL {
            let mut root = Node::Pane(Pane::new(1, tab(10)));
            root.split(1, edge, 90, Pane::new(2, tab(20))).unwrap();
            let places = places(&root);
            let new = places.iter().find(|(id, _)| *id == 2).unwrap().1;
            let old = places.iter().find(|(id, _)| *id == 1).unwrap().1;
            match edge {
                Edge::Left => assert!(new.right() < old.left()),
                Edge::Right => assert!(new.left() > old.right()),
                Edge::Top => assert!(new.bottom() < old.top()),
                Edge::Bottom => assert!(new.top() > old.bottom()),
            }
        }
        let mut root = Node::Pane(Pane::new(1, tab(10)));
        root.split(1, Edge::Right, 90, Pane::new(2, tab(20)))
            .unwrap();
        root.split(2, Edge::Bottom, 91, Pane::new(3, tab(30)))
            .unwrap();
        assert_eq!(
            places(&root),
            [
                (1, Rect::from_min_max(pos2(0.0, 0.0), pos2(800.0, 1008.0))),
                (2, Rect::from_min_max(pos2(808.0, 0.0), pos2(1608.0, 500.0))),
                (
                    3,
                    Rect::from_min_max(pos2(808.0, 508.0), pos2(1608.0, 1008.0))
                ),
            ]
        );
        assert!(root.split(7, Edge::Top, 92, Pane::new(4, tab(40))).is_err());
        assert_eq!(root.least(), MIN_PANE * 2.0 + Vec2::splat(GAP));
    }

    #[test]
    fn a_pane_left_empty_gives_its_room_to_the_one_beside_it() {
        let mut root = Node::Pane(Pane::new(1, tab(10)));
        root.split(1, Edge::Right, 90, Pane::new(2, tab(20)))
            .unwrap();
        root.split(2, Edge::Bottom, 91, Pane::new(3, tab(30)))
            .unwrap();
        assert_eq!(root.take(20).map(|tab| tab.id), Some(20));
        assert!(root.take(20).is_none());
        assert!(root.prune());
        let ids: Vec<u64> = root.panes().iter().map(|pane| pane.id).collect();
        assert_eq!(ids, [1, 3]);
        assert_eq!(places(&root)[1].1.height(), 1008.0);
        root.take(10);
        root.take(30);
        assert!(!root.prune());
    }

    #[test]
    fn closing_the_tab_on_show_shows_the_one_beside_it() {
        let mut pane = Pane::new(1, tab(10));
        pane.insert(1, tab(11));
        pane.insert(9, tab(12));
        assert_eq!(pane.active, 12);
        assert_eq!(pane.neighbour(1), Some(10));
        assert_eq!(pane.neighbour(-1), Some(11));
        pane.active = 11;
        pane.take(11);
        assert_eq!(pane.active, 12);
        pane.take(12);
        assert_eq!(pane.active, 10);
        pane.insert(0, tab(13));
        pane.take(10);
        assert_eq!(pane.active, 13);
    }

    #[test]
    fn a_handle_keeps_both_parts_wide_enough() {
        let mut root = Node::Pane(Pane::new(1, tab(10)));
        root.split(1, Edge::Right, 90, Pane::new(2, tab(20)))
            .unwrap();
        root.set_ratio(90, area().width(), 0.01);
        assert!((places(&root)[0].1.width() - MIN_PANE.x).abs() <= 1.0);
        root.set_ratio(90, area().width(), 0.99);
        assert!((places(&root)[1].1.width() - MIN_PANE.x).abs() <= 1.0);
        // A window too small for both shares what there is.
        let (mut panes, mut grips) = (Vec::new(), Vec::new());
        let small = Rect::from_min_size(pos2(0.0, 0.0), vec2(408.0, 300.0));
        root.layout(small, &mut panes, &mut grips);
        assert_eq!(panes[0].1.width(), 200.0);
    }
}
