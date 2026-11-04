//! The app palette's Artboard scope: the palette opens on a board's
//! commands (`OpenBoardCommands`), and a chosen row reaches the board as
//! `RunBoardCommand` with the command's id ([`take_board_command`]).

use gpui_kit::actions;

actions!(tools, [OpenBoardCommands]);
actions!(palette_commands, [RunBoardCommand]);

thread_local! {
    /// The Artboard action a row chose, for the board's `RunBoardCommand`.
    static BOARD_COMMAND: std::cell::Cell<Option<&'static str>> = const { std::cell::Cell::new(None) };
}

/// The palette chose the board command `id`.
pub fn choose(id: &'static str) {
    BOARD_COMMAND.with(|c| c.set(Some(id)));
}

/// The Artboard action the palette chose (`RunBoardCommand`), once.
pub fn take_board_command() -> Option<&'static str> {
    BOARD_COMMAND.with(|c| c.take())
}
