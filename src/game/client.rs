//! What the mod asks the game each frame: where the player is, and what the open menu shows.
use super::super::Game;
use super::catharsis_blocks as blocks;
use super::catharsis_stack::View;
use horizon_client::item_render::stack_view_shared;
use horizon_client::items::ItemStack;
use std::cell::RefCell;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Default)]
struct Seen {
    /// When the player's surroundings were read last.
    looked: Option<Instant>,
    /// The open menu as it was read last, and the packs it was read with.
    menu: Option<(String, Vec<Option<ItemStack>>, usize)>,
}

thread_local! {
    static SEEN: RefCell<Seen> = RefCell::default();
}

pub fn frame(game: &mut Game<'_>) {
    if ::catharsis::take_reload() {
        game.reload_packs();
    }
    let Some(loaded) = ::catharsis::loaded() else { return };
    SEEN.with_borrow_mut(|seen| {
        if seen.looked.is_none_or(|at| at.elapsed() >= Duration::from_millis(500)) {
            seen.looked = Some(Instant::now());
            let name = game.remote.as_ref().map(|remote| remote.profile_name.clone()).unwrap_or_default();
            let tab = game.native_client_tab_list();
            let lines: Vec<String> =
                tab.iter().flat_map(|tab| &tab.entries).map(|entry| entry.display.plain()).collect();
            ::catharsis::look_around(&name, lines.iter().map(String::as_str), game.world.day_time as i64);
            blocks::look(game, &loaded);
        }
        if ::catharsis::has_menus() {
            menu(game, seen, Arc::as_ptr(&loaded) as usize);
        }
    });
}

fn menu(game: &Game<'_>, seen: &mut Seen, packs: usize) {
    let size = game.container.map_or(0, |_| game.open_container_size());
    let title = if size > 0 { game.screen_title() } else { None };
    let Some(title) = title else {
        if seen.menu.take().is_some() {
            ::catharsis::menu(None);
        }
        return;
    };
    let same = seen.menu.as_ref().is_some_and(|(old, slots, from)| {
        *from == packs
            && *old == title
            && slots.len() == size
            && slots.iter().enumerate().all(|(n, slot)| slot == game.container_slot(n))
    });
    if same {
        return;
    }
    let stacks: Vec<_> = (0..size).map(|n| game.container_slot(n).clone()).collect();
    let slots: Vec<_> = stacks
        .iter()
        .enumerate()
        .filter_map(|(n, stack)| {
            let stack = stack.as_ref()?;
            let view = stack_view_shared(stack);
            Some(::catharsis::gui::Slot::new(n, &View(&view), &game.hover_name(stack)))
        })
        .collect();
    ::catharsis::menu(Some((&title, &slots)));
    seen.menu = Some((title, stacks, packs));
}
