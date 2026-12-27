use super::asset_manager::AssetManager;
use super::boot::Boot;
use super::client::{BattleTrackingInfo, Client};
use super::map::Map;
use super::*;
use crate::jobs::JobPromise;
use crate::threads::ThreadMessage;
use flume::Sender;
use indexmap::IndexSet;
use packets::{FreeCamOptions, MAX_IDLE_DURATION, ReferOptions, Reliability, ServerPacket};
use slotmap::{DenseSlotMap, SlotMap};
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;

pub struct Net {
    packet_orchestrator: Rc<RefCell<PacketOrchestrator>>,
    config: Rc<ServerConfig>,
    message_sender: Sender<ThreadMessage>,
    areas: HashMap<String, Area>,
    actors: slotmap::SlotMap<ActorId, Actor>,
    clients: HashMap<ActorId, Client>,
    sprites: DenseSlotMap<SpriteId, Sprite>,
    public_sprites: DenseSlotMap<PublicSpriteId, SpriteId>,
    asset_manager: AssetManager,
    active_plugin: usize,
    kick_list: Vec<Boot>,
    pending_commands: Vec<(Option<ActorId>, String)>,
    item_registry: HashMap<String, ItemDefinition>,
    active_battles: SlotMap<BattleId, IndexSet<ActorId>>,
    command_registry: CommandRegistry,
    shutting_down: bool,
}

impl Net {
    pub fn new(
        packet_orchestrator: Rc<RefCell<PacketOrchestrator>>,
        config: Rc<ServerConfig>,
        message_sender: Sender<ThreadMessage>,
    ) -> Net {
        use super::asset::get_map_path;
        use std::fs::{read_dir, read_to_string};

        let mut asset_manager = AssetManager::new();
        asset_manager.load_assets_from_dir("assets");
        asset_manager.load_mods_from_dir("mods");

        let mut areas = HashMap::new();
        let mut default_area_provided = false;

        for map_dir_entry in read_dir("./areas")
            .expect("Area folder missing! (./areas)")
            .flatten()
        {
            let map_path = map_dir_entry.path();
            let area_id = map_path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();

            if let Ok(raw_map) = read_to_string(&map_path) {
                let mut map = Map::from(&raw_map);

                if area_id == "default" {
                    default_area_provided = true
                }

                let map_path = get_map_path(&area_id);
                let map_asset = map.generate_asset();

                asset_manager.set_asset(map_path, map_asset);
                areas.insert(area_id.clone(), Area::new(area_id, map));
            }
        }

        if !default_area_provided {
            panic!("No default (default.tmx) area data found");
        }

        asset_manager.print_missing();

        Net {
            packet_orchestrator,
            config,
            message_sender,
            areas,
            actors: Default::default(),
            clients: HashMap::new(),
            sprites: Default::default(),
            public_sprites: Default::default(),
            asset_manager,
            active_plugin: 0,
            kick_list: Vec::new(),
            pending_commands: Vec::new(),
            item_registry: HashMap::new(),
            active_battles: Default::default(),
            command_registry: Default::default(),
            shutting_down: false,
        }
    }

    pub fn assets(&self) -> impl Iterator<Item = (&str, &Asset)> {
        self.asset_manager.assets()
    }

    pub fn get_asset(&self, path: &str) -> Option<&Asset> {
        self.asset_manager.get_asset(path)
    }

    pub fn set_asset(&mut self, path: String, asset: Asset) {
        self.asset_manager.set_asset(path.clone(), asset);

        update_cached_clients(
            &mut self.packet_orchestrator.borrow_mut(),
            self.config.args.max_payload_size,
            &self.asset_manager,
            &mut self.clients,
            &path,
        );
    }

    pub(crate) fn share_packages(&self, id: ActorId) {
        let mut orchestrator = self.packet_orchestrator.borrow_mut();
        let packet = ServerPacket::PackageList {
            packages: self.asset_manager.create_package_list(),
        };
        orchestrator.send_by_id(id, Reliability::ReliableOrdered, packet);
    }

    pub fn get_areas(&self) -> impl Iterator<Item = &Area> {
        self.areas.values()
    }

    pub fn get_area(&self, area_id: &str) -> Option<&Area> {
        self.areas.get(area_id)
    }

    pub fn get_area_mut(&mut self, area_id: &str) -> Option<&mut Area> {
        self.areas.get_mut(area_id)
    }

    pub fn add_area(&mut self, id: String, map: Map) {
        let mut map = map;

        if let Some(area) = self.areas.get_mut(&id) {
            area.set_map(map);
        } else {
            use super::asset::get_map_path;

            let map_path = get_map_path(&id);
            self.asset_manager.set_asset(map_path, map.generate_asset());
            self.areas.insert(id.clone(), Area::new(id, map));
        }
    }

    pub fn remove_area(&mut self, id: &str) {
        use super::asset::get_map_path;

        if id == "default" {
            log::error!("Can't delete default area!");
            return;
        }

        let map_path = get_map_path(id);
        self.asset_manager.remove_asset(&map_path);

        let Some(area) = self.areas.remove(id) else {
            return;
        };

        let player_ids = area.connected_players();

        for player_id in player_ids {
            let Some(client) = self.clients.get(player_id) else {
                continue;
            };

            // kick players that aren't warping away
            if client.warp_area == id {
                self.kick_player(*player_id, "Area destroyed", true);
            }
        }
    }

    pub fn command_registry_mut(&mut self) -> &mut CommandRegistry {
        &mut self.command_registry
    }

    pub fn remove_asset(&mut self, path: &str) {
        self.asset_manager.remove_asset(path);
    }

    pub fn get_actor(&self, id: ActorId) -> Option<&Actor> {
        self.actors.get(id)
    }

    pub(super) fn get_actor_mut(&mut self, id: ActorId) -> Option<&mut Actor> {
        self.actors.get_mut(id)
    }

    pub fn is_player(&self, id: ActorId) -> bool {
        self.clients.contains_key(&id)
    }

    pub fn is_bot(&self, id: ActorId) -> bool {
        self.actors.contains_key(id) && !self.is_player(id)
    }

    pub fn get_player_addr(&self, id: ActorId) -> Option<std::net::SocketAddr> {
        self.clients.get(&id).map(|client| client.socket_address)
    }

    #[allow(dead_code)]
    pub(super) fn get_client(&self, id: ActorId) -> Option<&Client> {
        self.clients.get(&id)
    }

    pub(super) fn get_client_mut(&mut self, id: ActorId) -> Option<&mut Client> {
        self.clients.get_mut(&id)
    }

    pub fn require_asset(&mut self, area_id: &str, asset_path: &str) {
        if let Some(area) = self.areas.get_mut(area_id) {
            ensure_asset(
                &mut self.packet_orchestrator.borrow_mut(),
                self.config.args.max_payload_size,
                &self.asset_manager,
                &mut self.clients,
                area.connected_players(),
                asset_path,
            );

            area.require_asset(asset_path.to_string());
        }
    }

    pub fn play_sound(&mut self, area_id: &str, path: &str) {
        if let Some(area) = self.areas.get(area_id) {
            ensure_asset(
                &mut self.packet_orchestrator.borrow_mut(),
                self.config.args.max_payload_size,
                &self.asset_manager,
                &mut self.clients,
                area.connected_players(),
                path,
            );

            broadcast_to_area(
                &mut self.packet_orchestrator.borrow_mut(),
                area,
                Reliability::Reliable,
                ServerPacket::PlaySound {
                    path: path.to_string(),
                },
            )
        }
    }

    pub fn set_actor_name(&mut self, id: ActorId, name: &str) {
        let Some(actor) = self.actors.get_mut(id) else {
            return;
        };

        actor.name = name.to_string();

        if self.clients.get(&id).is_some_and(|client| !client.ready) {
            // skip if client has not even been sent to anyone yet
            return;
        }

        let Some(area) = self.areas.get(&actor.area_id) else {
            return;
        };

        let packet = ServerPacket::ActorSetName {
            actor_id: id,
            name: name.to_string(),
        };

        broadcast_to_area(
            &mut self.packet_orchestrator.borrow_mut(),
            area,
            Reliability::Reliable,
            packet,
        );
    }

    pub fn set_actor_direction(&mut self, id: ActorId, direction: Direction) {
        if !self.clients.contains_key(&id) {
            // possibly a bot, set direction immediately
            if let Some(actor) = self.actors.get_mut(id) {
                actor.set_direction(direction);
            }

            return;
        }

        self.packet_orchestrator.borrow_mut().send_by_id(
            id,
            Reliability::ReliableOrdered,
            ServerPacket::FaceDirection { direction },
        );
    }

    pub fn set_actor_avatar(&mut self, id: ActorId, texture_path: &str, animation_path: &str) {
        let Some(actor) = self.actors.get_mut(id) else {
            return;
        };

        let Some(area) = self.areas.get(&actor.area_id) else {
            // area deleted, should be getting kicked
            return;
        };

        actor.texture_path = texture_path.to_string();
        actor.animation_path = animation_path.to_string();

        let packet = ServerPacket::ActorSetAvatar {
            actor_id: id,
            texture_path: texture_path.to_string(),
            animation_path: animation_path.to_string(),
        };

        // we'd normally skip if the player has not been sent to anyone yet
        // but for this we want to make sure the player sees this and updates their avatar
        // if the other players receive this, they'll just ignore it

        let packet_orchestrator = &mut *self.packet_orchestrator.borrow_mut();

        if area.connected_players().contains(&id) {
            ensure_assets(
                packet_orchestrator,
                self.config.args.max_payload_size,
                &self.asset_manager,
                &mut self.clients,
                area.connected_players(),
                [texture_path, animation_path].iter(),
            );

            broadcast_to_area(
                packet_orchestrator,
                area,
                Reliability::ReliableOrdered,
                packet,
            );
        } else if self.clients.contains_key(&id) {
            // player in the middle of tranferring
            // send their updated avatar

            ensure_assets(
                packet_orchestrator,
                self.config.args.max_payload_size,
                &self.asset_manager,
                &mut self.clients,
                &[id],
                [texture_path, animation_path].iter(),
            );

            packet_orchestrator.send_by_id(id, Reliability::ReliableOrdered, packet);
        }
    }

    pub fn set_actor_sprite_layer(&mut self, id: ActorId, sprite_layer: i32) {
        let Some(actor) = self.actors.get_mut(id) else {
            return;
        };

        actor.sprite_layer = sprite_layer;

        let Some(area) = self.areas.get(&actor.area_id) else {
            // area deleted, should be getting kicked
            return;
        };

        let packet_orchestrator = &mut *self.packet_orchestrator.borrow_mut();
        broadcast_to_area(
            packet_orchestrator,
            area,
            Reliability::ReliableOrdered,
            ServerPacket::ActorSetSpriteLayer {
                actor_id: id,
                sprite_layer,
            },
        );
    }

    pub fn set_actor_emote(&mut self, id: ActorId, emote_id: String) {
        let Some(actor) = self.actors.get(id) else {
            return;
        };

        let Some(area) = self.areas.get(&actor.area_id) else {
            // area deleted, should be getting kicked
            return;
        };

        let packet = ServerPacket::ActorEmote {
            actor_id: id,
            emote_id,
        };

        broadcast_to_area(
            &mut self.packet_orchestrator.borrow_mut(),
            area,
            Reliability::Reliable,
            packet,
        );
    }

    pub fn exclusive_actor_emote(
        &mut self,
        target_id: ActorId,
        emoter_id: ActorId,
        emote_id: String,
    ) {
        let packet = ServerPacket::ActorEmote {
            actor_id: emoter_id,
            emote_id,
        };

        self.packet_orchestrator
            .borrow_mut()
            .send_by_id(target_id, Reliability::Reliable, packet);
    }

    pub fn set_actor_map_color(&mut self, id: ActorId, color: (u8, u8, u8, u8)) {
        let Some(actor) = self.actors.get_mut(id) else {
            return;
        };

        actor.map_color = color;

        let Some(area) = self.areas.get(&actor.area_id) else {
            // area deleted, should be getting kicked
            return;
        };

        broadcast_to_area(
            &mut self.packet_orchestrator.borrow_mut(),
            area,
            Reliability::Reliable,
            ServerPacket::ActorMapColor {
                actor_id: id,
                color,
            },
        );
    }

    pub fn animate_actor(&mut self, id: ActorId, state: &str, loop_animation: bool) {
        let Some(actor) = self.actors.get_mut(id) else {
            return;
        };

        actor.current_animation = Some(state.to_string());
        actor.loop_animation = loop_animation;

        let Some(area) = self.areas.get(&actor.area_id) else {
            // area deleted, should be getting kicked
            return;
        };

        broadcast_to_area(
            &mut self.packet_orchestrator.borrow_mut(),
            area,
            Reliability::Reliable,
            ServerPacket::ActorAnimate {
                actor_id: id,
                state: state.to_string(),
                loop_animation,
            },
        );
    }

    pub fn animate_actor_properties(&mut self, id: ActorId, animation: Vec<ActorKeyFrame>) {
        use std::collections::HashSet;

        let Some(actor) = self.actors.get_mut(id) else {
            return;
        };

        let Some(area) = self.areas.get(&actor.area_id) else {
            // area deleted, should be getting kicked
            return;
        };

        let mut asset_paths = HashSet::<&str>::new();
        let mut final_x = actor.x;
        let mut final_y = actor.y;
        let mut final_z = actor.z;
        let mut final_direction = actor.direction;

        let is_player = self.clients.contains_key(&id);

        // store final values for new players, also track assets
        for keyframe in &animation {
            for (property, _) in &keyframe.property_steps {
                match property {
                    ActorProperty::Animation(value) => {
                        actor.current_animation = Some(value.clone());
                        actor.loop_animation = false;
                    }
                    ActorProperty::AnimationLoop(value) => {
                        actor.current_animation = Some(value.clone());
                        actor.loop_animation = true;
                    }
                    ActorProperty::X(value) => final_x = *value,
                    ActorProperty::Y(value) => final_y = *value,
                    ActorProperty::Z(value) => final_z = *value,
                    ActorProperty::ScaleX(value) => actor.scale_x = *value,
                    ActorProperty::ScaleY(value) => actor.scale_y = *value,
                    ActorProperty::Rotation(value) => actor.rotation = *value,
                    ActorProperty::Direction(value) => final_direction = *value,
                    ActorProperty::SoundEffect(value) | ActorProperty::SoundEffectLoop(value) => {
                        if value.starts_with("/server/") {
                            asset_paths.insert(value);
                        }
                    }
                    _ => {}
                }
            }
        }

        if is_player {
            ensure_assets(
                &mut self.packet_orchestrator.borrow_mut(),
                self.config.args.max_payload_size,
                &self.asset_manager,
                &mut self.clients,
                &[id],
                asset_paths.iter(),
            );
        } else {
            // set position directly, to avoid resetting the animation
            actor.x = final_x;
            actor.y = final_y;
            actor.z = final_z;
            actor.direction = final_direction;
        }

        broadcast_actor_keyframes(
            &mut self.packet_orchestrator.borrow_mut(),
            area,
            id,
            animation,
        );
    }

    pub fn is_player_in_widget(&self, id: ActorId) -> bool {
        if let Some(client) = self.clients.get(&id) {
            return client.is_in_widget();
        }

        false
    }

    pub fn is_player_shopping(&self, id: ActorId) -> bool {
        if let Some(client) = self.clients.get(&id) {
            return client.is_shopping();
        }

        false
    }

    pub fn preload_asset_for_player(&mut self, id: ActorId, asset_path: &str) {
        let Some(asset) = self.asset_manager.get_asset(asset_path) else {
            return;
        };

        ensure_asset(
            &mut self.packet_orchestrator.borrow_mut(),
            self.config.args.max_payload_size,
            &self.asset_manager,
            &mut self.clients,
            &[id],
            asset_path,
        );

        self.packet_orchestrator.borrow_mut().send_by_id(
            id,
            Reliability::ReliableOrdered,
            ServerPacket::Preload {
                asset_path: asset_path.to_string(),
                data_type: asset.data().data_type(),
            },
        );
    }

    pub fn play_sound_for_player(&mut self, id: ActorId, path: &str) {
        ensure_asset(
            &mut self.packet_orchestrator.borrow_mut(),
            self.config.args.max_payload_size,
            &self.asset_manager,
            &mut self.clients,
            &[id],
            path,
        );

        self.packet_orchestrator.borrow_mut().send_by_id(
            id,
            Reliability::ReliableOrdered,
            ServerPacket::PlaySound {
                path: path.to_string(),
            },
        );
    }

    pub fn exclude_object_for_player(&mut self, id: ActorId, object_id: u32) {
        self.packet_orchestrator.borrow_mut().send_by_id(
            id,
            Reliability::ReliableOrdered,
            ServerPacket::ExcludeObject { id: object_id },
        );
    }

    pub fn include_object_for_player(&mut self, id: ActorId, object_id: u32) {
        self.packet_orchestrator.borrow_mut().send_by_id(
            id,
            Reliability::ReliableOrdered,
            ServerPacket::IncludeObject { id: object_id },
        );
    }

    pub fn exclude_actor_for_player(&mut self, id: ActorId, actor_id: ActorId) {
        self.packet_orchestrator.borrow_mut().send_by_id(
            id,
            Reliability::ReliableOrdered,
            ServerPacket::ExcludeActor { actor_id },
        );
    }

    pub fn include_actor_for_player(&mut self, id: ActorId, actor_id: ActorId) {
        self.packet_orchestrator.borrow_mut().send_by_id(
            id,
            Reliability::ReliableOrdered,
            ServerPacket::IncludeActor { actor_id },
        );
    }

    pub fn move_player_camera(&mut self, id: ActorId, x: f32, y: f32, z: f32, hold_time: f32) {
        self.packet_orchestrator.borrow_mut().send_by_id(
            id,
            Reliability::ReliableOrdered,
            ServerPacket::MoveCamera {
                x,
                y,
                z,
                hold_duration: hold_time,
            },
        );
    }

    pub fn slide_player_camera(&mut self, id: ActorId, x: f32, y: f32, z: f32, duration: f32) {
        self.packet_orchestrator.borrow_mut().send_by_id(
            id,
            Reliability::ReliableOrdered,
            ServerPacket::SlideCamera { x, y, z, duration },
        );
    }

    pub fn shake_player_camera(&mut self, id: ActorId, strength: f32, duration: f32) {
        self.packet_orchestrator.borrow_mut().send_by_id(
            id,
            Reliability::ReliableOrdered,
            ServerPacket::ShakeCamera { strength, duration },
        );
    }

    pub fn fade_player_camera(&mut self, id: ActorId, color: (u8, u8, u8, u8), duration: f32) {
        self.packet_orchestrator.borrow_mut().send_by_id(
            id,
            Reliability::ReliableOrdered,
            ServerPacket::FadeCamera { duration, color },
        );
    }

    pub fn track_with_player_camera(&mut self, id: ActorId, actor_id: ActorId) {
        self.packet_orchestrator.borrow_mut().send_by_id(
            id,
            Reliability::ReliableOrdered,
            ServerPacket::TrackWithCamera { actor_id },
        );
    }

    pub fn enable_free_cam(&mut self, id: ActorId, options: FreeCamOptions) {
        self.packet_orchestrator.borrow_mut().send_by_id(
            id,
            Reliability::ReliableOrdered,
            ServerPacket::EnableFreeCam { options },
        )
    }

    pub fn disable_free_cam(&mut self, id: ActorId) {
        self.packet_orchestrator.borrow_mut().send_by_id(
            id,
            Reliability::ReliableOrdered,
            ServerPacket::DisableFreeCam,
        )
    }

    pub fn unlock_player_camera(&mut self, id: ActorId) {
        self.packet_orchestrator.borrow_mut().send_by_id(
            id,
            Reliability::ReliableOrdered,
            ServerPacket::UnlockCamera,
        );
    }

    pub fn is_player_input_locked(&self, id: ActorId) -> bool {
        if let Some(client) = self.clients.get(&id) {
            return client.input_locks > 0;
        }

        false
    }

    pub fn lock_player_input(&mut self, id: ActorId) {
        if let Some(client) = self.clients.get_mut(&id) {
            client.input_locks += 1;

            self.packet_orchestrator.borrow_mut().send(
                client.socket_address,
                Reliability::ReliableOrdered,
                ServerPacket::LockInput,
            );
        }
    }

    pub fn unlock_player_input(&mut self, id: ActorId) {
        if let Some(client) = self.clients.get_mut(&id) {
            if client.input_locks == 0 {
                return;
            }

            client.input_locks -= 1;

            self.packet_orchestrator.borrow_mut().send(
                client.socket_address,
                Reliability::ReliableOrdered,
                ServerPacket::UnlockInput,
            );
        }
    }

    pub fn is_player_movement_locked(&self, id: ActorId) -> bool {
        if let Some(client) = self.clients.get(&id) {
            return client.movement_locks > 0;
        }

        false
    }

    pub fn lock_player_movement(&mut self, id: ActorId) {
        if let Some(client) = self.clients.get_mut(&id) {
            client.movement_locks += 1;

            self.packet_orchestrator.borrow_mut().send(
                client.socket_address,
                Reliability::ReliableOrdered,
                ServerPacket::LockMovement,
            );
        }
    }

    pub fn unlock_player_movement(&mut self, id: ActorId) {
        if let Some(client) = self.clients.get_mut(&id) {
            if client.movement_locks == 0 {
                return;
            }

            client.movement_locks -= 1;

            self.packet_orchestrator.borrow_mut().send(
                client.socket_address,
                Reliability::ReliableOrdered,
                ServerPacket::UnlockMovement,
            );
        }
    }

    pub fn move_actor(
        &mut self,
        id: ActorId,
        warp: bool,
        x: f32,
        y: f32,
        z: f32,
        direction: Direction,
    ) {
        if let Some(client) = self.clients.get_mut(&id) {
            self.packet_orchestrator.borrow_mut().send(
                client.socket_address,
                Reliability::ReliableOrdered,
                ServerPacket::Teleport {
                    warp,
                    x,
                    y,
                    z,
                    direction,
                },
            );

            // set their warp position
            // useful for moving players requesting/connecting
            client.warp_x = x;
            client.warp_y = y;
            client.warp_z = z;
            client.warp_direction = direction;

            // don't update internal position, allow the client to update this
        } else if let Some(actor) = self.actors.get_mut(id) {
            let updated_direction = Direction::from_offset((x - actor.x, y - actor.y));

            if !matches!(updated_direction, Direction::None) {
                actor.set_direction(updated_direction);
            }

            actor.set_position(x, y, z);
        }
    }

    pub(crate) fn update_player_position(
        &mut self,
        id: ActorId,
        x: f32,
        y: f32,
        z: f32,
        direction: Direction,
    ) {
        let Some(actor) = self.actors.get_mut(id) else {
            return;
        };

        actor.set_position(x, y, z);
        actor.set_direction(direction);
    }

    pub fn set_hud_visibility(&mut self, id: ActorId, visible: bool) {
        let Some(client) = self.clients.get(&id) else {
            return;
        };

        let packet = if visible {
            ServerPacket::ShowHud
        } else {
            ServerPacket::HideHud
        };

        self.packet_orchestrator.borrow_mut().send(
            client.socket_address,
            Reliability::ReliableOrdered,
            packet,
        );
    }

    pub fn message_player(&mut self, id: ActorId, message: &str, textbox_options: TextboxOptions) {
        ensure_assets(
            &mut self.packet_orchestrator.borrow_mut(),
            self.config.args.max_payload_size,
            &self.asset_manager,
            &mut self.clients,
            &[id],
            textbox_options.dependencies(),
        );

        if let Some(client) = self.clients.get_mut(&id) {
            client.widget_tracker.track_textbox(self.active_plugin);

            self.packet_orchestrator.borrow_mut().send(
                client.socket_address,
                Reliability::ReliableOrdered,
                ServerPacket::Message {
                    message: message.to_string(),
                    textbox_options,
                },
            );
        }
    }

    pub fn message_player_auto(
        &mut self,
        id: ActorId,
        message: &str,
        close_delay: f32,
        textbox_options: TextboxOptions,
    ) {
        ensure_assets(
            &mut self.packet_orchestrator.borrow_mut(),
            self.config.args.max_payload_size,
            &self.asset_manager,
            &mut self.clients,
            &[id],
            textbox_options.dependencies(),
        );

        if let Some(client) = self.clients.get_mut(&id) {
            client.widget_tracker.track_textbox(self.active_plugin);

            self.packet_orchestrator.borrow_mut().send(
                client.socket_address,
                Reliability::ReliableOrdered,
                ServerPacket::AutoMessage {
                    message: message.to_string(),
                    close_delay,
                    textbox_options,
                },
            );
        }
    }

    pub fn question_player(&mut self, id: ActorId, message: &str, textbox_options: TextboxOptions) {
        ensure_assets(
            &mut self.packet_orchestrator.borrow_mut(),
            self.config.args.max_payload_size,
            &self.asset_manager,
            &mut self.clients,
            &[id],
            textbox_options.dependencies(),
        );

        if let Some(client) = self.clients.get_mut(&id) {
            client.widget_tracker.track_textbox(self.active_plugin);

            self.packet_orchestrator.borrow_mut().send(
                client.socket_address,
                Reliability::ReliableOrdered,
                ServerPacket::Question {
                    message: message.to_string(),
                    textbox_options,
                },
            );
        }
    }

    pub fn quiz_player(
        &mut self,
        id: ActorId,
        option_a: &str,
        option_b: &str,
        option_c: &str,
        textbox_options: TextboxOptions,
    ) {
        ensure_assets(
            &mut self.packet_orchestrator.borrow_mut(),
            self.config.args.max_payload_size,
            &self.asset_manager,
            &mut self.clients,
            &[id],
            textbox_options.dependencies(),
        );

        if let Some(client) = self.clients.get_mut(&id) {
            client.widget_tracker.track_textbox(self.active_plugin);

            self.packet_orchestrator.borrow_mut().send(
                client.socket_address,
                Reliability::ReliableOrdered,
                ServerPacket::Quiz {
                    option_a: option_a.to_string(),
                    option_b: option_b.to_string(),
                    option_c: option_c.to_string(),
                    textbox_options,
                },
            );
        }
    }

    pub fn prompt_player(&mut self, id: ActorId, textbox_options: TextboxOptions) {
        if let Some(client) = self.clients.get_mut(&id) {
            client.widget_tracker.track_textbox(self.active_plugin);

            self.packet_orchestrator.borrow_mut().send(
                client.socket_address,
                Reliability::ReliableOrdered,
                ServerPacket::Prompt { textbox_options },
            );
        }
    }

    pub fn open_board(
        &mut self,
        player_id: ActorId,
        topic: &str,
        color: (u8, u8, u8),
        posts: Vec<BbsPost>,
        open_instantly: bool,
    ) {
        let Some(client) = self.clients.get_mut(&player_id) else {
            return;
        };

        let mut packet_orchestrator = self.packet_orchestrator.borrow_mut();

        client.widget_tracker.track_board(self.active_plugin);

        packet_orchestrator.send(
            client.socket_address,
            Reliability::ReliableOrdered,
            ServerPacket::OpenBoard {
                topic: topic.to_string(),
                color,
                posts,
                open_instantly,
            },
        );
    }

    pub fn prepend_posts(
        &mut self,
        player_id: ActorId,
        reference: Option<&str>,
        posts: Vec<BbsPost>,
    ) {
        let Some(client) = self.clients.get_mut(&player_id) else {
            return;
        };

        let reference = reference.map(|reference_str| reference_str.to_string());

        self.packet_orchestrator.borrow_mut().send(
            client.socket_address,
            Reliability::ReliableOrdered,
            ServerPacket::PrependPosts { reference, posts },
        );
    }

    pub fn append_posts(
        &mut self,
        player_id: ActorId,
        reference: Option<&str>,
        posts: Vec<BbsPost>,
    ) {
        let Some(client) = self.clients.get_mut(&player_id) else {
            return;
        };

        let reference = reference.map(|reference_str| reference_str.to_string());

        self.packet_orchestrator.borrow_mut().send(
            client.socket_address,
            Reliability::ReliableOrdered,
            ServerPacket::AppendPosts { reference, posts },
        );
    }

    pub fn remove_post(&mut self, player_id: ActorId, post_id: &str) {
        if let Some(client) = self.clients.get(&player_id) {
            self.packet_orchestrator.borrow_mut().send(
                client.socket_address,
                Reliability::ReliableOrdered,
                ServerPacket::RemovePost {
                    id: post_id.to_string(),
                },
            );
        }
    }

    pub fn clear_board(&mut self, player_id: ActorId) {
        self.packet_orchestrator.borrow_mut().send_by_id(
            player_id,
            Reliability::ReliableOrdered,
            ServerPacket::ClearBoard,
        );
    }

    pub fn update_board_topic(&mut self, player_id: ActorId, topic: &str) {
        self.packet_orchestrator.borrow_mut().send_by_id(
            player_id,
            Reliability::ReliableOrdered,
            ServerPacket::UpdateBoardTopic {
                topic: topic.to_string(),
            },
        );
    }

    pub fn close_board(&mut self, player_id: ActorId) {
        self.packet_orchestrator.borrow_mut().send_by_id(
            player_id,
            Reliability::ReliableOrdered,
            ServerPacket::CloseBoard,
        );
    }

    pub fn open_shop(
        &mut self,
        player_id: ActorId,
        items: Vec<ShopItem>,
        textbox_options: TextboxOptions,
    ) {
        ensure_assets(
            &mut self.packet_orchestrator.borrow_mut(),
            self.config.args.max_payload_size,
            &self.asset_manager,
            &mut self.clients,
            &[player_id],
            textbox_options.dependencies(),
        );

        let Some(client) = self.clients.get_mut(&player_id) else {
            return;
        };

        client.widget_tracker.track_shop(self.active_plugin);

        let mut packet_orchestrator = self.packet_orchestrator.borrow_mut();

        packet_orchestrator.send(
            client.socket_address,
            Reliability::ReliableOrdered,
            ServerPacket::OpenShop { textbox_options },
        );

        packet_orchestrator.send(
            client.socket_address,
            Reliability::ReliableOrdered,
            ServerPacket::AppendShopItems {
                reference: None,
                items,
            },
        );
    }

    pub fn set_shop_message(&mut self, player_id: ActorId, message: String) {
        let Some(client) = self.clients.get_mut(&player_id) else {
            return;
        };

        let mut packet_orchestrator = self.packet_orchestrator.borrow_mut();
        packet_orchestrator.send(
            client.socket_address,
            Reliability::ReliableOrdered,
            ServerPacket::ShopMessage { message },
        );
    }

    pub fn prepend_shop_items(
        &mut self,
        player_id: ActorId,
        reference: Option<&str>,
        items: Vec<ShopItem>,
    ) {
        let Some(client) = self.clients.get_mut(&player_id) else {
            return;
        };

        let reference = reference.map(|reference_str| reference_str.to_string());

        self.packet_orchestrator.borrow_mut().send(
            client.socket_address,
            Reliability::ReliableOrdered,
            ServerPacket::PrependShopItems { reference, items },
        );
    }

    pub fn append_shop_items(
        &mut self,
        player_id: ActorId,
        reference: Option<&str>,
        items: Vec<ShopItem>,
    ) {
        let Some(client) = self.clients.get_mut(&player_id) else {
            return;
        };

        let reference = reference.map(|reference_str| reference_str.to_string());

        self.packet_orchestrator.borrow_mut().send(
            client.socket_address,
            Reliability::ReliableOrdered,
            ServerPacket::AppendShopItems { reference, items },
        );
    }

    pub fn update_shop_item(&mut self, player_id: ActorId, item: ShopItem) {
        let Some(client) = self.clients.get_mut(&player_id) else {
            return;
        };

        let mut packet_orchestrator = self.packet_orchestrator.borrow_mut();
        packet_orchestrator.send(
            client.socket_address,
            Reliability::ReliableOrdered,
            ServerPacket::UpdateShopItem { item },
        );
    }

    pub fn remove_shop_item(&mut self, player_id: ActorId, id: String) {
        let Some(client) = self.clients.get_mut(&player_id) else {
            return;
        };

        let mut packet_orchestrator = self.packet_orchestrator.borrow_mut();
        packet_orchestrator.send(
            client.socket_address,
            Reliability::ReliableOrdered,
            ServerPacket::RemoveShopItem { id },
        );
    }

    pub fn is_player_battling(&self, id: ActorId) -> bool {
        if let Some(client) = self.clients.get(&id) {
            return client.is_battling();
        }

        false
    }

    pub fn set_player_restrictions(&mut self, player_id: ActorId, restrictions_path: Option<&str>) {
        if let Some(restrictions_path) = restrictions_path {
            ensure_asset(
                &mut self.packet_orchestrator.borrow_mut(),
                self.config.args.max_payload_size,
                &self.asset_manager,
                &mut self.clients,
                &[player_id],
                restrictions_path,
            );
        };

        self.packet_orchestrator.borrow_mut().send_by_id(
            player_id,
            Reliability::ReliableOrdered,
            ServerPacket::Restrictions {
                restrictions_path: restrictions_path.map(|s| s.to_string()),
            },
        );
    }

    pub fn initiate_encounter(
        &mut self,
        player_id: ActorId,
        package_path: &str,
        data: Option<String>,
    ) -> Option<BattleId> {
        self.preload_package(&[player_id], package_path);

        let client = self.clients.get_mut(&player_id)?;
        let battle_id = self.active_battles.insert(IndexSet::from([player_id]));

        // update tracking
        let tracking_info = BattleTrackingInfo {
            battle_id,
            plugin_index: self.active_plugin,
            creation_time: Instant::now(),
            // unused
            player_index: 0,
            remote_addresses: Vec::new(),
        };

        client.battle_tracker.push_back(tracking_info);

        self.packet_orchestrator.borrow_mut().send(
            client.socket_address,
            Reliability::ReliableOrdered,
            ServerPacket::InitiateEncounter {
                battle_id,
                package_path: package_path.to_string(),
                data,
            },
        );

        Some(battle_id)
    }

    pub fn initiate_netplay(
        &mut self,
        ids: &[ActorId],
        package_path: Option<String>,
        data: Option<String>,
    ) -> Option<BattleId> {
        if let Some(package_path) = package_path.as_ref() {
            self.preload_package(ids, package_path);
        }

        // todo: put these clients in slow mode

        let remote_players: Vec<_> = ids
            .iter()
            .enumerate()
            .flat_map(|(i, id)| {
                self.clients.get(id).map(|client| RemotePlayerInfo {
                    index: i,
                    address: if client.force_relay {
                        None
                    } else {
                        Some(client.socket_address)
                    },
                    health: client.player_data.health,
                    base_health: client.player_data.base_health,
                    emotion: client.player_data.emotion.clone(),
                    nickname: self
                        .actors
                        .get(*id)
                        .map(|actor| actor.name.clone())
                        .unwrap_or_default(),
                })
            })
            .collect();

        if remote_players.is_empty() {
            return None;
        }

        let mut orchestrator = self.packet_orchestrator.borrow_mut();
        let seed = rand::random::<u64>();

        let battle_id = self.active_battles.insert_with_key(|battle_id| {
            let creation_time = Instant::now();
            let mut final_list = IndexSet::default();

            for (player_index, id) in ids.iter().enumerate() {
                let remote_addresses: Vec<_> = ids
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| *i != player_index)
                    .flat_map(|(_, id)| self.clients.get(id))
                    .map(|client| client.socket_address)
                    .collect();

                let Some(client) = self.clients.get_mut(id) else {
                    continue;
                };

                final_list.insert(*id);

                let tracking_info = BattleTrackingInfo {
                    battle_id,
                    creation_time,
                    plugin_index: self.active_plugin,
                    player_index,
                    remote_addresses,
                };

                client.battle_tracker.push_back(tracking_info);

                let remote_players: Vec<_> = remote_players
                    .iter()
                    .filter(|info| info.index != player_index)
                    .cloned()
                    .collect();

                orchestrator.send(
                    client.socket_address,
                    Reliability::ReliableOrdered,
                    ServerPacket::InitiateNetplay {
                        battle_id,
                        package_path: package_path.clone(),
                        data: data.clone(),
                        seed,
                        remote_players,
                    },
                );
            }

            final_list
        });

        Some(battle_id)
    }

    pub fn send_battle_message(&mut self, battle_id: BattleId, data: String) {
        let Some(players) = self.active_battles.get(battle_id) else {
            return;
        };

        let mut orchestrator = self.packet_orchestrator.borrow_mut();

        let addresses = players
            .iter()
            .flat_map(|player_id| self.clients.get(player_id))
            .map(|client| client.socket_address);

        orchestrator.send_to_many(
            addresses,
            Reliability::ReliableOrdered,
            ServerPacket::BattleMessage { battle_id, data },
        );
    }

    pub(super) fn end_battle_for_player(&mut self, battle_id: BattleId, id: ActorId) {
        let Some(players) = self.active_battles.get_mut(battle_id) else {
            log::warn!("Internal tracking error: Player ended a battle that didn't exist");
            return;
        };

        players.swap_remove(&id);

        if players.is_empty() {
            self.active_battles.remove(battle_id);
        }
    }

    pub fn refer_link(&mut self, player_id: ActorId, address: String) {
        let Some(client) = self.clients.get_mut(&player_id) else {
            return;
        };

        self.packet_orchestrator.borrow_mut().send(
            client.socket_address,
            Reliability::ReliableOrdered,
            ServerPacket::ReferLink { address },
        );
    }

    pub fn refer_server(&mut self, player_id: ActorId, name: String, address: String) {
        let Some(client) = self.clients.get_mut(&player_id) else {
            return;
        };

        self.packet_orchestrator.borrow_mut().send(
            client.socket_address,
            Reliability::ReliableOrdered,
            ServerPacket::ReferServer { name, address },
        );
    }

    pub fn refer_package(
        &mut self,
        player_id: ActorId,
        package_id: PackageId,
        options: ReferOptions,
    ) {
        let Some(client) = self.clients.get_mut(&player_id) else {
            return;
        };

        self.packet_orchestrator.borrow_mut().send(
            client.socket_address,
            Reliability::ReliableOrdered,
            ServerPacket::ReferPackage {
                package_id,
                options,
            },
        );
    }

    pub fn offer_package(&mut self, player_id: ActorId, package_path: &str) {
        ensure_asset(
            &mut self.packet_orchestrator.borrow_mut(),
            self.config.args.max_payload_size,
            &self.asset_manager,
            &mut self.clients,
            &[player_id],
            package_path,
        );

        let Some(client) = self.clients.get_mut(&player_id) else {
            return;
        };

        // send dependencies
        let dependency_chain = self
            .asset_manager
            .get_flattened_dependency_chain(package_path);

        let mut packets = Vec::new();
        packets.reserve_exact(dependency_chain.len());

        for asset_path in dependency_chain {
            let Some(asset) = self.asset_manager.get_asset(asset_path) else {
                log::warn!("No asset found with path {asset_path:?}");
                continue;
            };

            let Some(package_info) = asset.package_info() else {
                log::warn!("{asset_path:?} is not a package");
                continue;
            };

            packets.push(ServerPacket::OfferPackage {
                name: package_info.name.clone(),
                id: package_info.id.clone(),
                category: package_info.category,
                package_path: asset_path.to_string(),
            });
        }

        self.packet_orchestrator.borrow_mut().send_packets(
            client.socket_address,
            Reliability::ReliableOrdered,
            packets,
        );
    }

    pub fn preload_package(&mut self, player_ids: &[ActorId], package_path: &str) {
        ensure_asset(
            &mut self.packet_orchestrator.borrow_mut(),
            self.config.args.max_payload_size,
            &self.asset_manager,
            &mut self.clients,
            player_ids,
            package_path,
        );

        // send dependencies
        let dependency_chain = self
            .asset_manager
            .get_flattened_dependency_chain(package_path);

        let mut packets = Vec::new();
        packets.reserve_exact(dependency_chain.len());

        for asset_path in dependency_chain {
            let Some(asset) = self.asset_manager.get_asset(asset_path) else {
                log::warn!("No asset found with path {asset_path:?}");
                continue;
            };

            let Some(package_info) = asset.package_info() else {
                log::warn!("{asset_path:?} is not a package");
                continue;
            };

            packets.push(ServerPacket::LoadPackage {
                package_path: asset_path.to_string(),
                category: package_info.category,
            });
        }

        let mut packet_orchestrator = self.packet_orchestrator.borrow_mut();
        use packets::serialize;
        let packets: Vec<_> = packets.into_iter().map(serialize).collect();

        for id in player_ids {
            packet_orchestrator.send_byte_packets_by_id(
                *id,
                Reliability::ReliableOrdered,
                &packets,
            );
        }
    }

    pub fn is_player_busy(&self, id: ActorId) -> bool {
        if let Some(client) = self.clients.get(&id) {
            return client.is_busy();
        }

        true
    }

    pub fn get_player_data(&self, player_id: ActorId) -> Option<&PlayerData> {
        self.clients
            .get(&player_id)
            .map(|client| &client.player_data)
    }

    pub(crate) fn update_player_data(
        &mut self,
        player_id: ActorId,
        avatar_name: String,
        element: String,
        base_health: i32,
    ) {
        let client = self.clients.get_mut(&player_id).unwrap();
        let player_data = &mut client.player_data;

        player_data.avatar_name = avatar_name;
        player_data.element = element;
        player_data.base_health = base_health;
        player_data.health = player_data.max_health();
    }

    pub fn set_player_health(&mut self, player_id: ActorId, health: i32) {
        if let Some(client) = self.clients.get_mut(&player_id) {
            client.player_data.health = health;

            self.packet_orchestrator.borrow_mut().send(
                client.socket_address,
                Reliability::ReliableOrdered,
                ServerPacket::Health { health },
            );
        }
    }

    pub fn set_player_base_health(&mut self, player_id: ActorId, base_health: i32) {
        if let Some(client) = self.clients.get_mut(&player_id) {
            client.player_data.base_health = base_health;

            self.packet_orchestrator.borrow_mut().send(
                client.socket_address,
                Reliability::ReliableOrdered,
                ServerPacket::BaseHealth { base_health },
            );
        }
    }

    pub fn set_player_emotion(&mut self, player_id: ActorId, emotion: Emotion) {
        if let Some(client) = self.clients.get_mut(&player_id) {
            client.player_data.emotion = emotion.clone();

            self.packet_orchestrator.borrow_mut().send(
                client.socket_address,
                Reliability::ReliableOrdered,
                ServerPacket::Emotion { emotion },
            );
        }
    }

    pub fn set_player_money(&mut self, player_id: ActorId, money: u32) {
        if let Some(client) = self.clients.get_mut(&player_id) {
            client.player_data.money = money;

            self.packet_orchestrator.borrow_mut().send(
                client.socket_address,
                Reliability::ReliableOrdered,
                ServerPacket::Money { money },
            );
        }
    }

    pub fn get_item(&mut self, item_id: &str) -> Option<&ItemDefinition> {
        self.item_registry.get(item_id)
    }

    pub fn set_item(&mut self, item_id: String, item: ItemDefinition) {
        self.item_registry.insert(item_id, item);
    }

    pub fn total_items(&mut self) -> usize {
        self.item_registry.len()
    }

    pub fn give_player_item(&mut self, player_id: ActorId, item_id: String, count: isize) {
        let Some(client) = self.clients.get_mut(&player_id) else {
            return;
        };

        let item_definition =
            if let Some(item_definition) = self.item_registry.get(&item_id).cloned() {
                item_definition
            } else {
                log::warn!("No item found with id {item_id:?}");
                return;
            };

        if !client.player_data.inventory.item_registered(&item_id) {
            self.packet_orchestrator.borrow_mut().send(
                client.socket_address,
                Reliability::ReliableOrdered,
                ServerPacket::RegisterItem {
                    id: item_id.clone(),
                    item_definition,
                },
            );
        }

        // must come after the item_registered check
        // will register the item with the inventory
        client.player_data.inventory.give_item(&item_id, count);

        self.packet_orchestrator.borrow_mut().send(
            client.socket_address,
            Reliability::ReliableOrdered,
            ServerPacket::AddItem { id: item_id, count },
        );
    }

    pub fn give_player_card(
        &mut self,
        player_id: ActorId,
        package_id: PackageId,
        code: String,
        count: isize,
    ) {
        if let Some(client) = self.clients.get_mut(&player_id) {
            client.player_data.add_card(&package_id, &code, count);

            self.packet_orchestrator.borrow_mut().send(
                client.socket_address,
                Reliability::ReliableOrdered,
                ServerPacket::AddCard {
                    package_id,
                    code,
                    count,
                },
            );
        }
    }

    pub fn give_player_block(
        &mut self,
        player_id: ActorId,
        package_id: PackageId,
        color: BlockColor,
        count: isize,
    ) {
        if let Some(client) = self.clients.get_mut(&player_id) {
            client.player_data.add_block(&package_id, color, count);

            self.packet_orchestrator.borrow_mut().send(
                client.socket_address,
                Reliability::ReliableOrdered,
                ServerPacket::AddBlock {
                    package_id,
                    color,
                    count,
                },
            );
        }
    }

    pub fn enable_player_character(
        &mut self,
        player_id: ActorId,
        package_id: PackageId,
        enabled: bool,
    ) {
        if let Some(client) = self.clients.get_mut(&player_id) {
            client
                .player_data
                .enable_player_character(&package_id, enabled);

            self.packet_orchestrator.borrow_mut().send(
                client.socket_address,
                Reliability::ReliableOrdered,
                ServerPacket::EnablePlayableCharacter {
                    package_id,
                    enabled,
                },
            );
        }
    }

    pub fn is_player_equipment_locked(&self, id: ActorId) -> bool {
        if let Some(client) = self.clients.get(&id) {
            return client.equipment_locked;
        }

        false
    }

    pub fn lock_player_equipment(&mut self, id: ActorId) {
        if let Some(client) = self.clients.get_mut(&id) {
            if client.equipment_locked {
                return;
            }

            client.equipment_locked = true;

            self.packet_orchestrator.borrow_mut().send(
                client.socket_address,
                Reliability::ReliableOrdered,
                ServerPacket::LockEquipment,
            );
        }
    }

    pub fn unlock_player_equipment(&mut self, id: ActorId) {
        if let Some(client) = self.clients.get_mut(&id) {
            if !client.equipment_locked {
                return;
            }

            client.equipment_locked = false;

            self.packet_orchestrator.borrow_mut().send(
                client.socket_address,
                Reliability::ReliableOrdered,
                ServerPacket::UnlockEquipment,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn transfer_actor(
        &mut self,
        id: ActorId,
        area_id: &str,
        warp_in: bool,
        x: f32,
        y: f32,
        z: f32,
        direction: Direction,
    ) {
        if self.is_player(id) {
            self.transfer_player(id, area_id, warp_in, x, y, z, direction);
        } else {
            self.transfer_bot(id, area_id, warp_in, x, y, z, direction);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn transfer_player(
        &mut self,
        id: ActorId,
        area_id: &str,
        warp_in: bool,
        x: f32,
        y: f32,
        z: f32,
        direction: Direction,
    ) {
        if !self.areas.contains_key(area_id) {
            // non existent area
            return;
        }

        let Some(client) = self.clients.get_mut(&id) else {
            return;
        };

        let Some(actor) = self.actors.get_mut(id) else {
            log::error!("Missing actor for player {id:?}?");
            return;
        };

        let Some(previous_area) = self.areas.get_mut(&actor.area_id) else {
            // area deleted, should be getting kicked
            return;
        };

        client.warp_in = warp_in;
        client.warp_x = x;
        client.warp_y = y;
        client.warp_z = z;
        client.warp_direction = direction;
        client.warp_area = area_id.to_string();

        if !previous_area.connected_players().contains(&id) {
            // client has not been added to any area yet
            // assume client was transferred on initial connection by a plugin
            actor.area_id = area_id.to_string();
            return;
        }

        previous_area.remove_player(id);

        self.packet_orchestrator
            .borrow_mut()
            .leave_room(client.socket_address, previous_area.id());

        broadcast_to_area(
            &mut self.packet_orchestrator.borrow_mut(),
            previous_area,
            Reliability::ReliableOrdered,
            ServerPacket::ActorDisconnected {
                actor_id: id,
                warp_out: warp_in,
            },
        );

        if warp_in {
            self.packet_orchestrator.borrow_mut().send_by_id(
                id,
                Reliability::ReliableOrdered,
                ServerPacket::TransferWarp,
            );
        } else {
            self.complete_transfer(id)
        }
    }

    pub(super) fn complete_transfer(&mut self, id: ActorId) {
        let Some(client) = self.clients.get_mut(&id) else {
            return;
        };

        let Some(actor) = self.actors.get_mut(id) else {
            log::error!("Missing actor for player {id:?}?");
            return;
        };

        self.packet_orchestrator.borrow_mut().send(
            client.socket_address,
            Reliability::ReliableOrdered,
            ServerPacket::TransferStart,
        );

        let area_id = client.warp_area.clone();
        let Some(area) = self.areas.get_mut(&area_id) else {
            self.kick_player(id, "Area destroyed", true);
            return;
        };

        let texture_path = actor.texture_path.clone();
        let animation_path = actor.animation_path.clone();

        self.packet_orchestrator
            .borrow_mut()
            .join_room(client.socket_address, area_id.clone());

        ensure_assets(
            &mut self.packet_orchestrator.borrow_mut(),
            self.config.args.max_payload_size,
            &self.asset_manager,
            &mut self.clients,
            area.connected_players(),
            [texture_path.as_str(), animation_path.as_str()].iter(),
        );

        area.add_player(id);
        self.send_area(id, &area_id);

        let Some(client) = self.clients.get_mut(&id) else {
            log::error!("Client removed in the middle of complete_transfer?");
            return;
        };

        let Some(actor) = self.actors.get_mut(id) else {
            log::error!("Missing actor for player {id:?}?");
            return;
        };

        actor.area_id = area_id.to_string();
        client.transferring = true;
        client.ready = false;

        self.packet_orchestrator.borrow_mut().send(
            client.socket_address,
            Reliability::ReliableOrdered,
            ServerPacket::Teleport {
                warp: false,
                x: client.warp_x,
                y: client.warp_y,
                z: client.warp_z,
                direction: client.warp_direction,
            },
        );

        self.packet_orchestrator.borrow_mut().send(
            client.socket_address,
            Reliability::ReliableOrdered,
            ServerPacket::TransferComplete {
                warp_in: client.warp_in,
                direction: client.warp_direction,
            },
        );
    }

    pub fn transfer_server(&mut self, id: ActorId, address: &str, data: &str, warp_out: bool) {
        self.packet_orchestrator.borrow_mut().send_by_id(
            id,
            Reliability::ReliableOrdered,
            ServerPacket::TransferServer {
                address: address.to_string(),
                data: data.to_string(),
                warp_out,
            },
        );

        if let Some(client) = self.clients.get(&id) {
            self.kick_list.push(Boot {
                socket_address: client.socket_address,
                reason: String::from("Transferred"),
                notify_client: false,
                warp_out,
            });
        }
    }

    pub fn request_authorization(&mut self, id: ActorId, address: &str, data: &[u8]) {
        self.packet_orchestrator.borrow_mut().send_by_id(
            id,
            Reliability::ReliableOrdered,
            ServerPacket::Authorize {
                address: address.to_string(),
                data: data.to_vec(),
            },
        );
    }

    pub fn kick_player(&mut self, id: ActorId, reason: &str, warp_out: bool) {
        if let Some(client) = self.clients.get(&id) {
            self.kick_list.push(Boot {
                socket_address: client.socket_address,
                reason: reason.to_string(),
                notify_client: true,
                warp_out,
            });
        }
    }

    pub(super) fn take_kick_list(&mut self) -> Vec<Boot> {
        std::mem::take(&mut self.kick_list)
    }

    pub(super) fn add_client(
        &mut self,
        socket_address: std::net::SocketAddr,
        name: String,
        identity: Vec<u8>,
    ) -> ActorId {
        let area_id = String::from("default");
        let area = self.get_area_mut(&area_id).unwrap();
        let map = area.map();
        let (spawn_x, spawn_y, spawn_z) = map.spawn_position();
        let spawn_direction = map.spawn_direction();

        self.actors.insert_with_key(|id| {
            let (client, actor) = Client::new(
                id,
                socket_address,
                name,
                identity,
                area_id.clone(),
                spawn_x,
                spawn_y,
                spawn_z,
                spawn_direction,
            );

            let mut packet_orchestrator = self.packet_orchestrator.borrow_mut();
            packet_orchestrator.register_client(client.socket_address, id);

            self.clients.insert(id, client);

            actor
        })
    }

    pub(super) fn store_player_assets(&mut self, player_id: ActorId) -> Option<(String, String)> {
        use super::client::find_longest_frame_length;

        let client = self.clients.get_mut(&player_id).unwrap();

        let texture_data = client.texture_buffer.clone();
        let animation_data = String::from_utf8_lossy(&client.animation_buffer).into_owned();
        let mugshot_texture_data = client.mugshot_texture_buffer.clone();
        let mugshot_animation_data =
            String::from_utf8_lossy(&client.mugshot_animation_buffer).into_owned();

        // reset buffers to store new data later
        client.texture_buffer.clear();
        client.animation_buffer.clear();
        client.mugshot_texture_buffer.clear();
        client.mugshot_animation_buffer.clear();

        let avatar_dimensions_limit = self.config.args.avatar_dimensions_limit;

        if find_longest_frame_length(&animation_data) > avatar_dimensions_limit {
            let reason = format!(
                "Avatar has frames larger than limit {avatar_dimensions_limit}x{avatar_dimensions_limit}"
            );

            self.kick_player(player_id, &reason, true);

            return None;
        }

        let texture_path = asset::get_player_texture_path(player_id);
        let animation_path = asset::get_player_animation_path(player_id);
        let mugshot_texture_path = asset::get_player_mugshot_texture_path(player_id);
        let mugshot_animation_path = asset::get_player_mugshot_animation_path(player_id);

        let player_assets = [
            (
                texture_path.clone(),
                FileHash::hash(&texture_data),
                AssetData::Texture(texture_data),
            ),
            (
                animation_path.clone(),
                FileHash::hash(animation_data.as_bytes()),
                AssetData::compress_text(animation_data),
            ),
            (
                mugshot_texture_path,
                FileHash::hash(&mugshot_texture_data),
                AssetData::Texture(mugshot_texture_data),
            ),
            (
                mugshot_animation_path,
                FileHash::hash(mugshot_animation_data.as_bytes()),
                AssetData::compress_text(mugshot_animation_data),
            ),
        ];

        for (path, hash, data) in player_assets.into_iter() {
            self.set_asset(
                path,
                Asset {
                    data,
                    package_info: None,
                    alternate_names: Vec::new(),
                    dependencies: Vec::new(),
                    hash,
                    last_modified: 0,
                    cachable: true,
                    cache_to_disk: false,
                },
            );
        }

        Some((texture_path, animation_path))
    }

    pub(super) fn spawn_client(&mut self, id: ActorId) {
        let Some(client) = self.clients.get(&id) else {
            log::error!("Attempting to spawn a player without client data?");
            return;
        };

        let Some(actor) = self.actors.get_mut(id) else {
            log::error!("Missing actor for player {id:?}?");
            return;
        };

        let area_id = actor.area_id.clone();
        let texture_path = actor.texture_path.clone();
        let animation_path = actor.animation_path.clone();

        let Some(area) = self.areas.get_mut(&area_id) else {
            // area deleted, should be getting kicked
            return;
        };

        area.add_player(id);

        {
            let packet_orchestrator = &mut self.packet_orchestrator.borrow_mut();
            packet_orchestrator.join_room(client.socket_address, area_id.clone());

            ensure_assets(
                packet_orchestrator,
                self.config.args.max_payload_size,
                &self.asset_manager,
                &mut self.clients,
                area.connected_players(),
                [texture_path.as_str(), animation_path.as_str()].iter(),
            );
        }

        self.send_area(id, &area_id);

        let client = self.clients.get_mut(&id).unwrap();

        let packet = ServerPacket::Login {
            actor_id: id,
            warp_in: client.warp_in,
            spawn_x: client.warp_x,
            spawn_y: client.warp_y,
            spawn_z: client.warp_z,
            spawn_direction: client.warp_direction,
        };

        self.packet_orchestrator.borrow_mut().send(
            client.socket_address,
            Reliability::ReliableOrdered,
            packet,
        );
    }

    pub(super) fn connect_client(&mut self, player_id: ActorId) {
        self.packet_orchestrator.borrow_mut().send_by_id(
            player_id,
            Reliability::ReliableOrdered,
            ServerPacket::CompleteConnection,
        );
    }

    fn send_area(&mut self, player_id: ActorId, area_id: &str) {
        use super::asset::get_map_path;

        let area = self.areas.get(area_id).unwrap();

        let mut packets: Vec<ServerPacket> = Vec::new();
        let mut asset_paths: Vec<String> = area.required_assets().to_vec();

        // send map
        let map_path = get_map_path(area_id);
        asset_paths.push(map_path.clone());
        packets.push(ServerPacket::MapUpdate { map_path });

        // send clients
        for &other_player_id in area.connected_players() {
            if other_player_id == player_id {
                continue;
            }

            let Some(actor) = self.actors.get(other_player_id) else {
                log::error!("Area {area_id:?} contains deleted player actor?");
                continue;
            };

            asset_paths.push(actor.texture_path.clone());
            asset_paths.push(actor.animation_path.clone());

            packets.push(actor.create_spawn_packet(
                other_player_id,
                actor.x,
                actor.y,
                actor.z,
                false,
            ));
        }

        // send bots
        for &bot_id in area.connected_bots() {
            let Some(actor) = self.actors.get(bot_id) else {
                log::error!("Area {area_id:?} contains deleted bot actor?");
                continue;
            };

            asset_paths.push(actor.texture_path.clone());
            asset_paths.push(actor.animation_path.clone());

            packets.push(actor.create_spawn_packet(bot_id, actor.x, actor.y, actor.z, false));
        }

        // send public sprites
        for &sprite_id in self.public_sprites.values() {
            let sprite = &self.sprites[sprite_id];

            let Some(scope) =
                Self::resolve_sprite_packet_scope(&self.clients, &self.actors, sprite)
            else {
                continue;
            };

            if !scope.is_visible_to(area_id, player_id) {
                continue;
            }

            if let SpriteDefinition::Sprite {
                animation_path,
                texture_path,
                ..
            } = &sprite.definition
            {
                asset_paths.push(animation_path.clone());
                asset_paths.push(texture_path.clone());
            }

            packets.push(ServerPacket::SpriteCreated {
                sprite_id,
                definition: sprite.definition.clone(),
                attachment: sprite.attachment.clone(),
            });
        }

        let args = &self.config.args;

        if let (Some(animation_path), Some(texture_path)) = (
            args.emotes_animation_path.clone(),
            args.emotes_texture_path.clone(),
        ) {
            asset_paths.push(animation_path.clone());
            asset_paths.push(texture_path.clone());

            packets.push(ServerPacket::CustomEmotesPath {
                animation_path,
                texture_path,
            });
        }

        // build and collect packets to avoid lifetime overlap
        use packets::serialize;
        let packets: Vec<Vec<u8>> = packets.iter().map(serialize).collect();

        // send asset_packets before anything else
        for asset_path in asset_paths {
            ensure_asset(
                &mut self.packet_orchestrator.borrow_mut(),
                self.config.args.max_payload_size,
                &self.asset_manager,
                &mut self.clients,
                &[player_id],
                &asset_path,
            );
        }

        self.packet_orchestrator
            .borrow_mut()
            .send_byte_packets_by_id(player_id, Reliability::ReliableOrdered, &packets);
    }

    // handles first join and completed transfer
    pub(super) fn mark_client_ready(&mut self, id: ActorId) {
        let Some(client) = self.clients.get_mut(&id) else {
            return;
        };

        let Some(actor) = self.actors.get_mut(id) else {
            log::error!("Missing actor for player {id:?}?");
            return;
        };

        let Some(area) = self.areas.get(&actor.area_id) else {
            // area deleted, should be getting kicked
            return;
        };

        client.ready = true;
        client.transferring = false;

        let spawn_packet = actor.create_spawn_packet(
            id,
            client.warp_x,
            client.warp_y,
            client.warp_z,
            client.warp_in,
        );

        self.packet_orchestrator.borrow_mut().broadcast_to_room(
            area.id(),
            Reliability::ReliableOrdered,
            spawn_packet,
        );

        for sprite_id in actor.child_sprites.clone() {
            let sprite = self.sprites.get(sprite_id).unwrap();
            let definition = sprite.definition.clone();
            let attachment = sprite.attachment.clone();

            self.message_sprite_aware(sprite_id, |sprite_id| ServerPacket::SpriteCreated {
                sprite_id,
                definition,
                attachment,
            });
        }
    }

    pub(super) fn remove_player(&mut self, id: ActorId, warp_out: bool) {
        let Some(client) = self.clients.remove(&id) else {
            return;
        };

        for tracker in client.battle_tracker {
            self.end_battle_for_player(tracker.battle_id, id);
        }

        // remove assets
        let remove_list = [
            asset::get_player_texture_path(id),
            asset::get_player_animation_path(id),
            asset::get_player_mugshot_animation_path(id),
            asset::get_player_mugshot_texture_path(id),
        ];

        for asset_path in remove_list.iter() {
            self.asset_manager.remove_asset(asset_path);
        }

        let Some(actor) = self.actors.remove(id) else {
            log::error!("Player {id:?}'s actor already removed?");
            return;
        };

        // delete sprites
        for id in actor.child_sprites {
            let Some(sprite) = self.sprites.remove(id) else {
                continue;
            };

            if let Some(index) = sprite.public_sprite_id {
                self.public_sprites.remove(index);
            }
        }

        // remove from packet_orchestrator
        let mut packet_orchestrator = self.packet_orchestrator.borrow_mut();

        packet_orchestrator.unregister_client(client.socket_address);

        // remove player from the area
        let Some(area) = self.areas.get_mut(&actor.area_id) else {
            return;
        };

        area.remove_player(id);

        let packet = ServerPacket::ActorDisconnected {
            actor_id: id,
            warp_out,
        };

        broadcast_to_area(
            &mut packet_orchestrator,
            area,
            Reliability::ReliableOrdered,
            packet,
        );
    }

    pub fn add_bot(&mut self, actor: Actor, warp_in: bool) -> ActorId {
        self.actors.insert_with_key(|id| {
            if let Some(area) = self.areas.get_mut(&actor.area_id) {
                area.add_bot(id);

                let packet = actor.create_spawn_packet(id, actor.x, actor.y, actor.z, warp_in);

                ensure_assets(
                    &mut self.packet_orchestrator.borrow_mut(),
                    self.config.args.max_payload_size,
                    &self.asset_manager,
                    &mut self.clients,
                    area.connected_players(),
                    [actor.texture_path.as_str(), actor.animation_path.as_str()].iter(),
                );

                broadcast_to_area(
                    &mut self.packet_orchestrator.borrow_mut(),
                    area,
                    Reliability::ReliableOrdered,
                    packet,
                );
            }

            actor
        })
    }

    pub fn remove_bot(&mut self, id: ActorId, warp_out: bool) {
        if self.clients.contains_key(&id) {
            // this is a player not a bot
            return;
        }

        let Some(actor) = self.actors.remove(id) else {
            return;
        };

        // delete sprites
        for id in actor.child_sprites {
            let Some(sprite) = self.sprites.remove(id) else {
                continue;
            };

            if let Some(index) = sprite.public_sprite_id {
                self.public_sprites.remove(index);
            }
        }

        // remove bot from the area
        let Some(area) = self.areas.get_mut(&actor.area_id) else {
            return;
        };

        area.remove_bot(id);

        let packet = ServerPacket::ActorDisconnected {
            actor_id: id,
            warp_out,
        };

        broadcast_to_area(
            &mut self.packet_orchestrator.borrow_mut(),
            area,
            Reliability::ReliableOrdered,
            packet,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn transfer_bot(
        &mut self,
        id: ActorId,
        area_id: &str,
        warp_in: bool,
        x: f32,
        y: f32,
        z: f32,
        direction: Direction,
    ) {
        if !self.areas.contains_key(area_id) {
            // non existent area
            return;
        }

        if self.clients.contains_key(&id) {
            // this is a player not a bot
            return;
        }

        let Some(actor) = self.actors.get_mut(id) else {
            return;
        };

        if let Some(previous_area) = self.areas.get_mut(&actor.area_id) {
            previous_area.remove_bot(id);

            broadcast_to_area(
                &mut self.packet_orchestrator.borrow_mut(),
                previous_area,
                Reliability::ReliableOrdered,
                ServerPacket::ActorDisconnected {
                    actor_id: id,
                    warp_out: warp_in,
                },
            );
        }

        actor.area_id = area_id.to_string();
        actor.x = x;
        actor.y = y;
        actor.z = z;

        if !direction.is_none() {
            actor.direction = direction;
        }

        let area = self.areas.get_mut(area_id).unwrap();
        area.add_bot(id);

        ensure_assets(
            &mut self.packet_orchestrator.borrow_mut(),
            self.config.args.max_payload_size,
            &self.asset_manager,
            &mut self.clients,
            area.connected_players(),
            [actor.texture_path.as_str(), actor.animation_path.as_str()].iter(),
        );

        broadcast_to_area(
            &mut self.packet_orchestrator.borrow_mut(),
            area,
            Reliability::ReliableOrdered,
            actor.create_spawn_packet(id, actor.x, actor.y, actor.z, warp_in),
        );

        let actor = self.actors.get(id).unwrap();
        let area = self.areas.get(area_id).unwrap();

        for sprite_id in &actor.child_sprites {
            let sprite = self.sprites.get(*sprite_id).unwrap();

            ensure_assets(
                &mut self.packet_orchestrator.borrow_mut(),
                self.config.args.max_payload_size,
                &self.asset_manager,
                &mut self.clients,
                area.connected_players(),
                sprite.definition.dependencies(),
            );

            let Some(scope) =
                Self::resolve_sprite_packet_scope(&self.clients, &self.actors, sprite)
            else {
                continue;
            };

            broadcast_to_scope(
                &mut self.packet_orchestrator.borrow_mut(),
                scope,
                &self.areas,
                Reliability::ReliableOrdered,
                ServerPacket::SpriteCreated {
                    sprite_id: *sprite_id,
                    definition: sprite.definition.clone(),
                    attachment: sprite.attachment.clone(),
                },
            );
        }
    }

    pub fn create_sprite(
        &mut self,
        client_id_restriction: Option<ActorId>,
        attachment: SpriteAttachment,
        definition: SpriteDefinition,
    ) -> SpriteId {
        let id = self.sprites.insert_with_key(|id| {
            let public_sprites_index = if client_id_restriction.is_none() {
                Some(self.public_sprites.insert(id))
            } else {
                None
            };

            Sprite {
                attachment: attachment.clone(),
                definition: definition.clone(),
                public_sprite_id: public_sprites_index,
                client_id_restriction,
            }
        });

        if let SpriteParent::Actor(actor_id) = &attachment.parent
            && let Some(actor) = self.actors.get_mut(*actor_id)
        {
            actor.child_sprites.push(id);
        }

        // resolve relevant scope for notifying creation
        let sprite = &self.sprites[id];
        let scope = Self::resolve_sprite_packet_scope(&self.clients, &self.actors, sprite)
            .map(|scope| scope.into_owned());

        let Some(scope) = scope else {
            // no clients to send packets to
            return id;
        };

        // send assets
        ensure_scope_has_assets(
            &mut self.packet_orchestrator.borrow_mut(),
            self.config.args.max_payload_size,
            &self.asset_manager,
            &self.areas,
            &mut self.clients,
            &scope,
            definition.dependencies(),
        );

        // send creation packet
        let packet = ServerPacket::SpriteCreated {
            sprite_id: id,
            definition,
            attachment,
        };

        broadcast_to_scope(
            &mut self.packet_orchestrator.borrow_mut(),
            scope,
            &self.areas,
            Reliability::ReliableOrdered,
            packet,
        );

        id
    }

    pub fn animate_sprite(&mut self, sprite_id: SpriteId, state: String, loop_animation: bool) {
        let Some(sprite) = self.sprites.get_mut(sprite_id) else {
            return;
        };

        let SpriteDefinition::Sprite {
            animation_state,
            animation_loops,
            ..
        } = &mut sprite.definition
        else {
            return;
        };

        animation_state.clone_from(&state);
        *animation_loops = loop_animation;

        self.message_sprite_aware(sprite_id, |sprite_id| ServerPacket::SpriteAnimate {
            sprite_id,
            state,
            loop_animation,
        });
    }

    pub fn remove_sprite(&mut self, sprite_id: SpriteId) {
        self.message_sprite_aware(sprite_id, |sprite_id| ServerPacket::SpriteDeleted {
            sprite_id,
        });

        let Some(sprite) = self.sprites.remove(sprite_id) else {
            return;
        };

        if let Some(id) = sprite.public_sprite_id {
            self.public_sprites.remove(id);
        }

        if let SpriteParent::Actor(actor_id) = &sprite.attachment.parent {
            let mut empty = Vec::new();

            let id_list = if let Some(actor) = self.actors.get_mut(*actor_id) {
                &mut actor.child_sprites
            } else {
                &mut empty
            };

            if let Some(index) = id_list.iter().position(|id| id == &sprite_id) {
                id_list.remove(index);
            }
        }
    }

    fn message_sprite_aware(
        &mut self,
        sprite_id: SpriteId,
        callback: impl FnOnce(SpriteId) -> ServerPacket,
    ) {
        let Some(sprite) = self.sprites.get(sprite_id) else {
            return;
        };

        let Some(scope) = Self::resolve_sprite_packet_scope(&self.clients, &self.actors, sprite)
        else {
            return;
        };

        let packet = callback(sprite_id);

        broadcast_to_scope(
            &mut self.packet_orchestrator.borrow_mut(),
            scope,
            &self.areas,
            Reliability::ReliableOrdered,
            packet,
        );
    }

    fn resolve_sprite_packet_scope<'a>(
        clients: &'a HashMap<ActorId, Client>,
        actors: &'a slotmap::SlotMap<ActorId, Actor>,
        sprite: &'a Sprite,
    ) -> Option<PacketScope<'a>> {
        if let Some(client_id) = &sprite.client_id_restriction {
            if let SpriteParent::Actor(actor_id) = &sprite.attachment.parent {
                // test if the parent actor has spawned
                let actor_spawned = client_id == actor_id
                    || clients
                        .get(actor_id)
                        .map(|client| client.ready)
                        .unwrap_or(true);

                if !actor_spawned {
                    return None;
                }
            }

            // send the packet just to this client
            return Some(PacketScope::Client(*client_id));
        }

        // assume public as there's no client_id_restriction

        if let SpriteParent::Actor(actor_id) = &sprite.attachment.parent {
            // send just to clients in the same area as the actor
            if clients.get(actor_id).is_some_and(|client| !client.ready) {
                // if the client isn't ready only send to the client
                // we'll send sprites again when the client is marked ready
                return Some(PacketScope::Client(*actor_id));
            }

            let area_id = actors.get(*actor_id).map(|actor| &actor.area_id);

            return Some(PacketScope::Area(Cow::Borrowed(area_id?)));
        }

        // broadcast to everyone
        Some(PacketScope::All)
    }

    pub fn request_update_synchronization(&mut self) {
        self.packet_orchestrator
            .borrow_mut()
            .request_update_synchronization();
    }

    pub fn request_disable_update_synchronization(&mut self) {
        self.packet_orchestrator
            .borrow_mut()
            .request_disable_update_synchronization();
    }

    pub fn poll_server(&mut self, address: String) -> JobPromise {
        let message_sender = self.message_sender.clone();
        let promise = JobPromise::new();
        let out_promise = promise.clone();

        smol::spawn(async move {
            if let Some(socket_address) =
                packets::address_parsing::resolve_socket_addr(&address, Default::default()).await
            {
                message_sender
                    .send(ThreadMessage::PollServer {
                        socket_address,
                        promise,
                    })
                    .unwrap();
            }
        })
        .detach();

        out_promise
    }

    pub fn message_server(&mut self, address: String, data: Vec<u8>) {
        let message_sender = self.message_sender.clone();

        smol::spawn(async move {
            if let Some(socket_address) =
                packets::address_parsing::resolve_socket_addr(&address, Default::default()).await
            {
                message_sender
                    .send(ThreadMessage::MessageServer {
                        socket_address,
                        data,
                    })
                    .unwrap();
            }
        })
        .detach();
    }

    pub fn print_to(&mut self, player_id: Option<ActorId>, message: &str) {
        if player_id.is_none() {
            log::info!("{message}");
        }
    }

    pub fn warn_to(&mut self, player_id: Option<ActorId>, message: &str) {
        if player_id.is_none() {
            log::warn!("{message}");
        }
    }

    pub fn error_to(&mut self, player_id: Option<ActorId>, message: &str) {
        if player_id.is_none() {
            log::error!("{message}");
        }
    }

    pub fn queue_command(&mut self, player_id: Option<ActorId>, command: String) {
        let end = command
            .find(|c: char| c.is_whitespace())
            .unwrap_or(command.len());

        if !self
            .command_registry
            .contains_command(command[..end].trim_start())
        {
            self.warn_to(player_id, "Unknown command");
            return;
        }

        self.pending_commands.push((player_id, command));
    }

    pub(super) fn take_commands(&mut self) -> Vec<(Option<ActorId>, String)> {
        std::mem::take(&mut self.pending_commands)
    }

    pub fn shutdown(&mut self) {
        self.shutting_down = true;
    }

    pub fn shutting_down(&self) -> bool {
        self.shutting_down
    }

    // ugly opengl like context storing
    // needed to correctly track message owners send without adding extra parameters
    // luckily not visible to plugin authors
    pub(super) fn set_active_plugin(&mut self, active_plugin: usize) {
        self.active_plugin = active_plugin;
    }

    pub(super) fn tick(&mut self) {
        self.broadcast_actor_positions();
        self.broadcast_map_changes();
    }

    fn broadcast_actor_positions(&mut self) {
        use std::time::Instant;

        let now = Instant::now();

        for (id, actor) in &self.actors {
            let time_since_last_movement = now - actor.last_movement_time;

            if time_since_last_movement > MAX_IDLE_DURATION {
                continue;
            }

            let Some(area) = self.areas.get(&actor.area_id) else {
                continue;
            };

            let packet = ServerPacket::ActorMove {
                actor_id: id,
                x: actor.x,
                y: actor.y,
                z: actor.z,
                direction: actor.direction,
            };

            broadcast_to_area(
                &mut self.packet_orchestrator.borrow_mut(),
                area,
                Reliability::UnreliableSequenced,
                packet,
            );
        }
    }

    fn broadcast_map_changes(&mut self) {
        use super::asset::get_map_path;

        for area in self.areas.values_mut() {
            let map_path = get_map_path(area.id());
            let map = area.map_mut();

            if map.asset_is_stale() {
                let map_asset = map.generate_asset();

                self.asset_manager.set_asset(map_path.clone(), map_asset);
                update_cached_clients(
                    &mut self.packet_orchestrator.borrow_mut(),
                    self.config.args.max_payload_size,
                    &self.asset_manager,
                    &mut self.clients,
                    &map_path,
                );

                let packet = ServerPacket::MapUpdate {
                    map_path: map_path.clone(),
                };

                broadcast_to_area(
                    &mut self.packet_orchestrator.borrow_mut(),
                    area,
                    Reliability::ReliableOrdered,
                    packet,
                );
            }
        }
    }
}

fn broadcast_actor_keyframes(
    packet_orchestrator: &mut PacketOrchestrator,
    area: &Area,
    id: ActorId,
    keyframes: Vec<ActorKeyFrame>,
) {
    packet_orchestrator.broadcast_to_room(
        area.id(),
        Reliability::ReliableOrdered,
        ServerPacket::ActorPropertyKeyFrames {
            actor_id: id,
            keyframes,
        },
    );
}

fn update_cached_clients(
    packet_orchestrator: &mut PacketOrchestrator,
    max_payload_size: u16,
    asset_manager: &AssetManager,
    clients: &mut HashMap<ActorId, Client>,
    asset_path: &str,
) {
    use packets::serialize;

    let mut dependencies = asset_manager.get_flattened_dependency_chain(asset_path);
    dependencies.pop();

    let reliability = Reliability::ReliableOrdered;

    let mut clients_to_update: Vec<&mut Client> = clients
        .values_mut()
        .filter(|client| client.cached_assets.contains(asset_path))
        .collect();

    // ensuring dependencies
    for asset_path in dependencies {
        if let Some(asset) = asset_manager.get_asset(asset_path) {
            let mut byte_vecs = Vec::new();

            for client in &mut clients_to_update {
                if client.cached_assets.contains(asset_path) {
                    continue;
                }

                client.cached_assets.insert(asset_path.to_string());

                // lazily create stream
                if byte_vecs.is_empty() {
                    byte_vecs =
                        ServerPacket::create_asset_stream(max_payload_size, asset_path, asset)
                            .map(serialize)
                            .collect();
                }

                packet_orchestrator.send_byte_packets(
                    client.socket_address,
                    reliability,
                    &byte_vecs,
                );
            }
        }
    }

    // updating clients who have this asset
    if let Some(asset) = asset_manager.get_asset(asset_path) {
        let byte_vecs: Vec<Vec<u8>> =
            ServerPacket::create_asset_stream(max_payload_size, asset_path, asset)
                .map(serialize)
                .collect();

        for client in &mut clients_to_update {
            packet_orchestrator.send_byte_packets(client.socket_address, reliability, &byte_vecs);
        }
    }
}

fn broadcast_to_area(
    packet_orchestrator: &mut PacketOrchestrator,
    area: &Area,
    reliability: Reliability,
    packet: ServerPacket,
) {
    packet_orchestrator.broadcast_to_room(area.id(), reliability, packet);
}

fn broadcast_to_scope(
    packet_orchestrator: &mut PacketOrchestrator,
    scope: PacketScope,
    areas: &HashMap<String, Area>,
    reliability: Reliability,
    packet: ServerPacket,
) {
    match scope {
        PacketScope::All => {
            packet_orchestrator.broadcast_to_clients(reliability, packet);
        }
        PacketScope::Area(area_id) => {
            if let Some(area) = areas.get(area_id.as_ref()) {
                broadcast_to_area(packet_orchestrator, area, reliability, packet);
            }
        }
        PacketScope::Client(id) => {
            packet_orchestrator.send_by_id(id, reliability, packet);
        }
    }
}

fn ensure_asset<PI, P>(
    packet_orchestrator: &mut PacketOrchestrator,
    max_payload_size: u16,
    asset_manager: &AssetManager,
    clients: &mut HashMap<ActorId, Client>,
    player_ids: PI,
    asset_path: &str,
) where
    PI: IntoIterator<Item = P> + Clone,
    P: std::ops::Deref<Target = ActorId>,
{
    if !asset_path.starts_with("/server") {
        return;
    }

    let assets_to_send = asset_manager.get_flattened_dependency_chain(asset_path);

    if assets_to_send.is_empty() {
        log::warn!("No asset found with path {asset_path:?}");
        return;
    }

    for asset_path in assets_to_send {
        let Some(asset) = asset_manager.get_asset(asset_path) else {
            log::warn!("No asset found with path {asset_path:?}");
            continue;
        };

        let mut byte_vecs = Vec::new();

        for player_id in player_ids.clone() {
            let Some(client) = clients.get_mut(player_id.deref()) else {
                continue;
            };

            if asset.cachable && client.cached_assets.contains(asset_path) {
                continue;
            }

            // lazily create stream
            if byte_vecs.is_empty() {
                use packets::serialize;

                byte_vecs = ServerPacket::create_asset_stream(max_payload_size, asset_path, asset)
                    .map(serialize)
                    .collect();
            }

            if asset.cachable {
                client.cached_assets.insert(asset_path.to_string());
            }

            packet_orchestrator.send_byte_packets(
                client.socket_address,
                Reliability::ReliableOrdered,
                &byte_vecs,
            );
        }
    }
}

fn ensure_assets<AI, A, PI, P>(
    packet_orchestrator: &mut PacketOrchestrator,
    max_payload_size: u16,
    asset_manager: &AssetManager,
    clients: &mut HashMap<ActorId, Client>,
    player_ids: PI,
    asset_paths: AI,
) where
    AI: IntoIterator<Item = A>,
    A: AsRef<str>,
    PI: IntoIterator<Item = P> + Clone,
    P: std::ops::Deref<Target = ActorId>,
{
    for asset_path in asset_paths {
        ensure_asset(
            packet_orchestrator,
            max_payload_size,
            asset_manager,
            clients,
            player_ids.clone(),
            asset_path.as_ref(),
        );
    }
}

fn ensure_scope_has_assets<AI, A>(
    packet_orchestrator: &mut PacketOrchestrator,
    max_payload_size: u16,
    asset_manager: &AssetManager,
    areas: &HashMap<String, Area>,
    clients: &mut HashMap<ActorId, Client>,
    scope: &PacketScope,
    asset_paths: AI,
) where
    AI: IntoIterator<Item = A> + Clone,
    A: AsRef<str>,
{
    match scope {
        PacketScope::All => {
            for area in areas.values() {
                ensure_assets(
                    packet_orchestrator,
                    max_payload_size,
                    asset_manager,
                    clients,
                    area.connected_players(),
                    asset_paths.clone(),
                );
            }
        }
        PacketScope::Area(area_id) => {
            if let Some(area) = areas.get(area_id.as_ref()) {
                ensure_assets(
                    packet_orchestrator,
                    max_payload_size,
                    asset_manager,
                    clients,
                    area.connected_players(),
                    asset_paths,
                );
            }
        }
        PacketScope::Client(id) => {
            ensure_assets(
                packet_orchestrator,
                max_payload_size,
                asset_manager,
                clients,
                &[*id],
                asset_paths,
            );
        }
    }
}
