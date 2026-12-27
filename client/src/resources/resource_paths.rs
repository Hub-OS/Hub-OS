use std::sync::OnceLock;

static GAME_PATH: OnceLock<String> = OnceLock::new();
static DATA_PATH: OnceLock<String> = OnceLock::new();

pub struct ResourcePaths;

pub struct ResourcePathsOptions {
    pub game_path: String,
    pub data_path: String,
    pub log_path: Option<String>,
}

impl ResourcePaths {
    pub const VIRTUAL_PREFIX: &str = "/virtual/";
    pub const SEPARATOR: &str = "/";

    // Music
    pub const SOUND_FONT: &str = "resources/music/soundfont.sf2";
    // these check folder and .ogg
    pub const MAIN_MENU_MUSIC: &str = "resources/music/main_menu";
    pub const CUSTOMIZE_MUSIC: &str = "resources/music/customize";
    pub const BATTLE_MUSIC: &str = "resources/music/battle";
    pub const OVERWORLD_MUSIC: &str = "resources/music/overworld";
    pub const CREDITS_MUSIC: &str = "resources/music/credits";

    // SFX
    pub const START_GAME_SFX: &str = "resources/sfx/start_game.ogg";
    pub const CURSOR_MOVE_SFX: &str = "resources/sfx/cursor_move.ogg";
    pub const CURSOR_SELECT_SFX: &str = "resources/sfx/cursor_select.ogg";
    pub const CURSOR_CANCEL_SFX: &str = "resources/sfx/cursor_cancel.ogg";
    pub const CURSOR_ERROR_SFX: &str = "resources/sfx/cursor_error.ogg";
    pub const MENU_CLOSE_SFX: &str = "resources/sfx/menu_close.ogg";
    pub const PAGE_TURN_SFX: &str = "resources/sfx/page_open.ogg";
    pub const TEXT_BLIP_SFX: &str = "resources/sfx/text.ogg";
    pub const CUSTOMIZE_START_SFX: &str = "resources/sfx/customize_start.ogg";
    pub const CUSTOMIZE_EMPTY_SFX: &str = "resources/sfx/customize_empty.ogg";
    pub const CUSTOMIZE_BLOCK_SFX: &str = "resources/sfx/customize_block.ogg";
    pub const CUSTOMIZE_COMPLETE_SFX: &str = "resources/sfx/customize_complete.ogg";
    pub const TRANSMISSION_SFX: &str = "resources/sfx/transmission.ogg";
    pub const WARP_SFX: &str = "resources/sfx/warp.ogg";
    pub const BATTLE_TRANSITION_SFX: &str = "resources/sfx/battle_transition.ogg";
    pub const APPEAR_SFX: &str = "resources/sfx/appear.ogg";
    pub const CARD_SELECT_OPEN_SFX: &str = "resources/sfx/card_select_open.ogg";
    pub const CARD_SELECT_CONFIRM_SFX: &str = "resources/sfx/card_select_confirm.ogg";
    pub const CARD_SELECT_TOGGLE_SFX: &str = "resources/sfx/card_select_toggle.ogg";
    pub const FORM_SELECT_OPEN_SFX: &str = "resources/sfx/page_open.ogg";
    pub const FORM_SELECT_CLOSE_SFX: &str = "resources/sfx/page_close.ogg";
    pub const TURN_GAUGE_SFX: &str = "resources/sfx/turn_gauge_full.ogg";
    pub const TIME_FREEZE_SFX: &str = "resources/sfx/time_freeze.ogg";
    pub const TILE_BREAK_SFX: &str = "resources/sfx/tile_break.ogg";
    pub const TRAP_SFX: &str = "resources/sfx/trap.ogg";
    pub const SHINE_SFX: &str = "resources/sfx/shine.ogg";
    pub const FORM_SELECT_SFX: &str = "resources/sfx/form_select.ogg";
    pub const FORM_SFX: &str = "resources/sfx/form_activate.ogg";
    pub const FORM_REVERT_SFX: &str = "resources/sfx/form_deactivate.ogg";
    pub const ATTACK_CHARGING_SFX: &str = "resources/sfx/attack_charging.ogg";
    pub const ATTACK_CHARGED_SFX: &str = "resources/sfx/attack_charged.ogg";
    pub const COUNTER_HIT_SFX: &str = "resources/sfx/counter_hit.ogg";
    pub const LOW_HP_SFX: &str = "resources/sfx/low_hp.ogg";
    pub const PLAYER_DELETED_SFX: &str = "resources/sfx/player_deleted.ogg";
    pub const HURT_SFX: &str = "resources/sfx/hurt.ogg";
    pub const HURT_OPPONENT_SFX: &str = "resources/sfx/hurt_opponent.ogg";
    pub const HURT_OBSTACLE_SFX: &str = "resources/sfx/hurt_obstacle.ogg";
    pub const EXPLODE_SFX: &str = "resources/sfx/explode.ogg";
    pub const DARK_CARD_SFX: &str = "resources/sfx/dark_card.ogg";
    pub const INDICATE_SFX: &str = "resources/sfx/indicate.ogg";
    pub const CRAFT_SFX: &str = "resources/sfx/craft.ogg";

    // General
    pub const BLANK: &str = "";
    pub const PIXEL: &str = "resources/scenes/shared/white_pixel.png";
    pub const FONTS: &str = "resources/scenes/shared/fonts.png";
    pub const FONTS_ANIMATION: &str = "resources/scenes/shared/fonts.animation";
    pub const SUB_SCENE: &str = "resources/scenes/shared/sub_scene.png";
    pub const SUB_SCENE_ANIMATION: &str = "resources/scenes/shared/sub_scene.animation";
    pub const PAGE_ARROW: &str = "resources/scenes/shared/page_arrow.png";
    pub const PAGE_ARROW_ANIMATION: &str = "resources/scenes/shared/page_arrow.animation";
    pub const MORE_ARROWS: &str = "resources/scenes/shared/more_arrows.png";
    pub const MORE_ARROWS_ANIMATION: &str = "resources/scenes/shared/more_arrows.animation";
    pub const SELECT_CURSOR: &str = "resources/scenes/shared/select_cursor.png";
    pub const SELECT_CURSOR_ANIMATION: &str = "resources/scenes/shared/select_cursor.animation";
    pub const ICON_CURSOR: &str = "resources/scenes/shared/icon_cursor.png";
    pub const ICON_CURSOR_ANIMATION: &str = "resources/scenes/shared/icon_cursor.animation";
    pub const SCROLLBAR_THUMB: &str = "resources/scenes/shared/scrollbar.png";
    pub const UI_NINE_PATCHES: &str = "resources/scenes/shared/ui_nine_patches.png";
    pub const UI_NINE_PATCHES_ANIMATION: &str = "resources/scenes/shared/ui_nine_patches.animation";
    pub const ELEMENT_FRAME: &str = "resources/scenes/shared/element_frame.png";
    pub const UNKNOWN_ELEMENT: &str = "resources/scenes/shared/unknown_element.png";
    pub const CARD_ICON_MISSING: &str = "resources/scenes/shared/card_icon_missing.png";
    pub const CARD_PREVIEW_MISSING: &str = "resources/scenes/shared/card_missing.png";
    pub const REGULAR_CARD: &str = "resources/scenes/shared/regular_card.png";
    pub const REGULAR_CARD_ANIMATION: &str = "resources/scenes/shared/regular_card.animation";
    pub const FULL_CARD: &str = "resources/scenes/shared/full_card.png";
    pub const FULL_CARD_ANIMATION: &str = "resources/scenes/shared/full_card.animation";
    pub const CARD_PROPERTIES: &str = "resources/scenes/shared/card_properties.png";
    pub const CARD_PROPERTIES_ANIMATION: &str = "resources/scenes/shared/card_properties.animation";
    pub const STATUS_ICONS: &str = "resources/scenes/shared/status_icons.png";
    pub const STATUS_ICONS_ANIMATION: &str = "resources/scenes/shared/status_icons.animation";
    pub const HEALTH_FRAME: &str = "resources/scenes/shared/health_frame.png";
    pub const HEALTH_FRAME_ANIMATION: &str = "resources/scenes/shared/health_frame.animation";
    pub const UNREAD: &str = "resources/scenes/shared/unread.png";
    pub const UNREAD_ANIMATION: &str = "resources/scenes/shared/unread.animation";
    pub const GUIDE_MUG: &str = "resources/scenes/shared/guide_mug.png";
    pub const GUIDE_MUG_ANIMATION: &str = "resources/scenes/shared/guide_mug.animation";

    // Virtual Inpur / Mobile Overlay
    pub const VIRTUAL_CONTROLLER: &str = "resources/scenes/virtual_controller/buttons.png";
    pub const VIRTUAL_CONTROLLER_ANIMATION: &str =
        "resources/scenes/virtual_controller/buttons.animation";
    pub const VIRTUAL_CONTROLLER_EDIT_ANIMATION: &str =
        "resources/scenes/virtual_controller/ui.animation";

    // Textbox
    pub const TEXTBOX_CURSOR: &str = "resources/scenes/shared/textbox_cursor.png";
    pub const TEXTBOX_CURSOR_ANIMATION: &str = "resources/scenes/shared/textbox_cursor.animation";
    pub const TEXTBOX_NEXT: &str = "resources/scenes/shared/textbox_next.png";
    pub const TEXTBOX_NEXT_ANIMATION: &str = "resources/scenes/shared/textbox_next.animation";
    pub const NAVIGATION_TEXTBOX: &str = "resources/scenes/shared/navigation_textbox.png";
    pub const NAVIGATION_TEXTBOX_ANIMATION: &str =
        "resources/scenes/shared/navigation_textbox.animation";

    // BootScene
    pub const BOOT_UI: &str = "resources/scenes/boot/ui.png";
    pub const BOOT_UI_ANIMATION: &str = "resources/scenes/boot/ui.animation";

    // MainMenuScene
    pub const MAIN_MENU_ROOT: &str = "resources/scenes/main_menu/";
    pub const MAIN_MENU_BG: &str = "resources/scenes/main_menu/bg.png";
    pub const MAIN_MENU_BG_ANIMATION: &str = "resources/scenes/main_menu/bg.animation";
    pub const MAIN_MENU_UI: &str = "resources/scenes/main_menu/ui.png";
    pub const MAIN_MENU_UI_ANIMATION: &str = "resources/scenes/main_menu/ui.animation";

    // ServerListScene
    pub const SERVER_LIST_UI: &str = "resources/scenes/server_list/ui.png";
    pub const SERVER_LIST_UI_ANIMATION: &str = "resources/scenes/server_list/ui.animation";

    // InitialConnectScene
    pub const INITIAL_CONNECT_BG: &str = "resources/scenes/initial_connection/bg.png";
    pub const INITIAL_CONNECT_BG_ANIMATION: &str =
        "resources/scenes/initial_connection/bg.animation";

    // OverworldSceneBase
    pub const OVERWORLD_TEXTBOX: &str = "resources/scenes/overworld/textbox.png";
    pub const OVERWORLD_TEXTBOX_ANIMATION: &str = "resources/scenes/overworld/textbox.animation";
    pub const OVERWORLD_WARP: &str = "resources/scenes/overworld/warp.png";
    pub const OVERWORLD_WARP_ANIMATION: &str = "resources/scenes/overworld/warp.animation";
    pub const OVERWORLD_EMOTES: &str = "resources/scenes/overworld/emotes/emotes.png";
    pub const OVERWORLD_EMOTES_ANIMATION: &str =
        "resources/scenes/overworld/emotes/emotes.animation";
    pub const OVERWORLD_EMOTE_UI: &str = "resources/scenes/overworld/emotes/ui.png";
    pub const OVERWORLD_EMOTE_UI_ANIMATION: &str = "resources/scenes/overworld/emotes/ui.animation";
    pub const OVERWORLD_MAP_BG: &str = "resources/scenes/overworld/map/bg.png";
    pub const OVERWORLD_MAP_BG_ANIMATION: &str = "resources/scenes/overworld/map/bg.animation";
    pub const OVERWORLD_MAP_OVERLAY: &str = "resources/scenes/overworld/map/overlay.png";
    pub const OVERWORLD_MAP_OVERLAY_ARROWS: &str =
        "resources/scenes/overworld/map/overlay_arrows.png";
    pub const OVERWORLD_MAP_MARKERS: &str = "resources/scenes/overworld/map/markers.png";
    pub const OVERWORLD_MAP_MARKERS_ANIMATION: &str =
        "resources/scenes/overworld/map/markers.animation";
    pub const OVERWORLD_BBS: &str = "resources/scenes/overworld/bbs/bbs.png";
    pub const OVERWORLD_BBS_ANIMATION: &str = "resources/scenes/overworld/bbs/bbs.animation";
    pub const OVERWORLD_SHOP_BG: &str = "resources/scenes/overworld/shop/bg.png";
    pub const OVERWORLD_SHOP_BG_ANIMATION: &str = "resources/scenes/overworld/shop/bg.animation";
    pub const OVERWORLD_SHOP: &str = "resources/scenes/overworld/shop/ui.png";
    pub const OVERWORLD_SHOP_ANIMATION: &str = "resources/scenes/overworld/shop/ui.animation";
    pub const ITEMS_UI_ANIMATION: &str = "resources/scenes/overworld/items/ui.animation";
    pub const ITEM_DESCRIPTION: &str = "resources/scenes/overworld/items/item_bg.png";

    // DeckListScene
    pub const DECKS_UI: &str = "resources/scenes/deck_list/ui.png";
    pub const DECKS_UI_ANIMATION: &str = "resources/scenes/deck_list/ui.animation";
    pub const DECKS_CURSOR: &str = "resources/scenes/deck_list/cursor.png";
    pub const DECKS_CURSOR_ANIMATION: &str = "resources/scenes/deck_list/cursor.animation";

    // DeckEditorScene
    pub const DECK_UI: &str = "resources/scenes/deck_editor/ui.png";
    pub const DECK_UI_ANIMATION: &str = "resources/scenes/deck_editor/ui.animation";

    // LibraryScene
    pub const LIBRARY_UI: &str = "resources/scenes/library/ui.png";
    pub const LIBRARY_UI_ANIMATION: &str = "resources/scenes/library/ui.animation";

    // CharacterScene
    pub const CHARACTER_UI: &str = "resources/scenes/character_status/ui.png";
    pub const CHARACTER_UI_ANIMATION: &str = "resources/scenes/character_status/ui.animation";

    // BlocksScene
    pub const BLOCKS_BG: &str = "resources/scenes/blocks/bg.png";
    pub const BLOCKS_BG_ANIMATION: &str = "resources/scenes/blocks/bg.animation";
    pub const BLOCKS_UI: &str = "resources/scenes/blocks/ui.png";
    pub const BLOCKS_UI_ANIMATION: &str = "resources/scenes/blocks/ui.animation";
    pub const BLOCKS_PREVIEW_ANIMATION: &str = "resources/scenes/blocks/preview.animation";

    // CharacterSelectScene
    pub const CHARACTER_SELECT_UI: &str = "resources/scenes/character_select/ui.png";
    pub const CHARACTER_SELECT_UI_ANIMATION: &str =
        "resources/scenes/character_select/ui.animation";
    pub const CHARACTER_SELECT_CURSOR: &str = "resources/scenes/character_select/cursor.png";
    pub const CHARACTER_SELECT_CURSOR_ANIMATION: &str =
        "resources/scenes/character_select/cursor.animation";

    // ManageSwitchDriveScene
    pub const SWITCH_DRIVE_UI: &str = "resources/scenes/switch_drives/ui.png";
    pub const SWITCH_DRIVE_UI_ANIMATION: &str = "resources/scenes/switch_drives/ui.animation";

    // KeyItemsScene
    pub const KEY_ITEMS_UI_ANIMATION: &str = "resources/scenes/key_items/ui.animation";
    pub const KEY_ITEMS_MUG: &str = "resources/scenes/key_items/mug.png";

    // BattleSelectScene
    pub const BATTLE_SELECT_UI: &str = "resources/scenes/battle_select/ui.png";
    pub const BATTLE_SELECT_UI_ANIMATION: &str = "resources/scenes/battle_select/ui.animation";

    // BattleScene
    pub const BATTLE_BG: &str = "resources/scenes/battle/bg.png";
    pub const BATTLE_BG_ANIMATION: &str = "resources/scenes/battle/bg.animation";
    pub const BATTLE_TILES: &str = "resources/scenes/battle/tiles.png";
    pub const BATTLE_TILE_HOLE_ANIMATION: &str = "resources/scenes/battle/tile_hole.animation";
    pub const BATTLE_TILE_NORMAL_ANIMATION: &str = "resources/scenes/battle/tile_normal.animation";
    pub const BATTLE_TILE_CRACKED_ANIMATION: &str =
        "resources/scenes/battle/tile_cracked.animation";
    pub const BATTLE_TILE_BROKEN_ANIMATION: &str = "resources/scenes/battle/tile_broken.animation";
    pub const BATTLE_SHADOW_SMALL: &str = "resources/scenes/battle/shadow_small.png";
    pub const BATTLE_SHADOW_BIG: &str = "resources/scenes/battle/shadow_big.png";
    pub const BATTLE_CHARGE: &str = "resources/scenes/battle/charge.png";
    pub const BATTLE_CHARGE_ANIMATION: &str = "resources/scenes/battle/charge.animation";
    pub const BATTLE_CARD_CHARGE: &str = "resources/scenes/battle/card_charge.png";
    pub const BATTLE_CARD_CHARGE_ANIMATION: &str = "resources/scenes/battle/card_charge.animation";
    pub const BATTLE_SHINE: &str = "resources/scenes/battle/shine.png";
    pub const BATTLE_SHINE_ANIMATION: &str = "resources/scenes/battle/shine.animation";
    pub const BATTLE_CARD_SELECT: &str = "resources/scenes/battle/card_select.png";
    pub const BATTLE_CARD_SELECT_ANIMATION: &str = "resources/scenes/battle/card_select.animation";
    pub const BATTLE_RECIPE: &str = "resources/scenes/battle/recipe.png";
    pub const BATTLE_RECIPE_ANIMATION: &str = "resources/scenes/battle/recipe.animation";
    pub const BATTLE_TURN_GAUGE: &str = "resources/scenes/battle/turn_gauge.png";
    pub const BATTLE_TURN_GAUGE_ANIMATION: &str = "resources/scenes/battle/turn_gauge.animation";
    pub const BATTLE_EXPLOSION: &str = "resources/scenes/battle/explosion.png";
    pub const BATTLE_EXPLOSION_ANIMATION: &str = "resources/scenes/battle/explosion.animation";
    pub const BATTLE_STATUSES: &str = "resources/scenes/battle/statuses.png";
    pub const BATTLE_STATUSES_ANIMATION: &str = "resources/scenes/battle/statuses.animation";
    pub const BATTLE_POOF: &str = "resources/scenes/battle/poof.png";
    pub const BATTLE_POOF_ANIMATION: &str = "resources/scenes/battle/poof.animation";
    pub const BATTLE_ALERT: &str = "resources/scenes/battle/alert.png";
    pub const BATTLE_ALERT_ANIMATION: &str = "resources/scenes/battle/alert.animation";
    pub const BATTLE_TRAP_ALERT: &str = "resources/scenes/battle/trap_alert.png";
    pub const BATTLE_TRAP_ALERT_ANIMATION: &str = "resources/scenes/battle/trap_alert.animation";
    pub const BATTLE_INPUTS: &str = "resources/scenes/battle/inputs.png";
    pub const BATTLE_INPUTS_ANIMATION: &str = "resources/scenes/battle/inputs.animation";

    // ConfigScene
    pub const CONFIG_UI_ANIMATION: &str = "resources/scenes/config/ui.animation";

    // PackagesScene
    pub const PACKAGES_UI_ANIMATION: &str = "resources/scenes/packages/ui.animation";
    pub const INSTALL_STATUS: &str = "resources/scenes/packages/install_status.png";
    pub const INSTALL_STATUS_ANIMATION: &str = "resources/scenes/packages/install_status.animation";
    pub const PACKAGE_ICON: &str = "resources/scenes/packages/package_categories.png";
    pub const PACKAGE_ICON_ANIMATION: &str =
        "resources/scenes/packages/package_categories.animation";

    // PackageScene
    pub const PACKAGE_UI_ANIMATION: &str = "resources/scenes/package/ui.animation";
    pub const PACKAGE_PREVIEW: &str = "resources/scenes/package/preview.png";
    pub const PACKAGE_PREVIEW_ANIMATION: &str = "resources/scenes/package/preview.animation";

    // PackageUpdatesScene
    pub const PACKAGE_UPDATES_UI_ANIMATION: &str = "resources/scenes/package_updates/ui.animation";

    // ResourceOrderScene
    pub const RESOURCE_ORDER_UI_ANIMATION: &str = "resources/scenes/resource_order/ui.animation";

    // SyncDataScene
    pub const SYNC_DATA_UI_ANIMATION: &str = "resources/scenes/sync_data/ui.animation";

    // CreditsScene
    pub const CREDITS_BG: &str = "resources/scenes/credits/bg.png";
    pub const CREDITS_BG_ANIMATION: &str = "resources/scenes/credits/bg.animation";

    pub fn init_game_folders(options: ResourcePathsOptions) {
        let _ = GAME_PATH.set(options.game_path);
        let _ = DATA_PATH.set(options.data_path);
    }

    pub fn game_folder() -> &'static str {
        GAME_PATH.get().unwrap()
    }

    pub fn data_folder() -> &'static str {
        DATA_PATH.get().unwrap()
    }

    pub fn server_cache_folder() -> String {
        Self::data_folder_absolute("cache/servers") + "/"
    }

    pub fn mod_cache_folder() -> String {
        Self::data_folder_absolute("cache/mods") + "/"
    }

    pub fn identity_folder() -> String {
        Self::data_folder_absolute("identity") + "/"
    }

    pub fn is_absolute(path_str: &str) -> bool {
        use std::path::Path;

        path_str.starts_with('/') || Path::new(&path_str).is_absolute()
    }

    pub fn game_folder_absolute(path_str: &str) -> String {
        Self::game_folder().to_string() + &Self::clean(path_str)
    }

    pub fn data_folder_absolute(path_str: &str) -> String {
        Self::data_folder().to_string() + &Self::clean(path_str)
    }

    pub fn verify_path_case(path_str: &str) -> bool {
        if cfg!(target_os = "windows") {
            let Ok(canon_path) = std::fs::canonicalize(path_str) else {
                return false;
            };

            let path = std::path::PathBuf::from(path_str);

            for (input, canon) in path.iter().rev().zip(canon_path.iter().rev()) {
                if input == canon {
                    continue;
                }

                let lowercase_input = input.to_string_lossy().to_lowercase();
                let lowercase_canon = canon.to_string_lossy().to_lowercase();

                if lowercase_input != lowercase_canon {
                    // assuming symlink / similar
                    break;
                }

                return false;
            }
        }

        true
    }

    pub fn clean(path_str: &str) -> String {
        packets::zip::clean_path(path_str)
    }

    pub fn clean_folder(path_str: &str) -> String {
        Self::clean(path_str) + Self::SEPARATOR
    }

    pub fn parent(path_str: &str) -> Option<&str> {
        let last_index = path_str.len().max(1) - 1;
        let slash_index = path_str[..last_index].rfind('/')?;

        Some(&path_str[..slash_index + 1])
    }

    /// Returns the name of the file with extension
    pub fn file_name(path_str: &str) -> Option<&str> {
        let start_index = path_str
            .rfind('/')
            .map(|slash_index| slash_index + 1)
            .unwrap_or_default();

        Some(&path_str[start_index..])
    }

    pub fn shorten(path_str: &str) -> String {
        path_str
            .strip_prefix(Self::game_folder())
            .or_else(|| path_str.strip_prefix(Self::data_folder()))
            .unwrap_or(path_str)
            .to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean() {
        assert_eq!(ResourcePaths::clean("./.\\test"), String::from("test"));
        assert_eq!(ResourcePaths::clean("./\\test"), String::from("test"));
        assert_eq!(ResourcePaths::clean("../test"), String::from("../test"));
        assert_eq!(ResourcePaths::clean("..\\test"), String::from("../test"));
    }

    #[test]
    fn parent() {
        assert_eq!(ResourcePaths::parent("a/b/c"), Some("a/b/"));
        assert_eq!(ResourcePaths::parent("a/b/"), Some("a/"));
        assert_eq!(ResourcePaths::parent("a/"), None);
        assert_eq!(ResourcePaths::parent("a"), None);
        assert_eq!(ResourcePaths::parent(""), None);
    }
}
