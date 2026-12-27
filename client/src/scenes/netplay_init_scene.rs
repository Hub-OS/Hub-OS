use super::BattleScene;
use crate::battle::{BattleProps, PlayerSetup};
use crate::bindable::SpriteColorMode;
use crate::packages::PackageNamespace;
use crate::render::*;
use crate::resources::*;
use crate::saves::Card;
use crate::transitions::{HoldColorScene, flash_color};
use framework::prelude::*;
use futures::Future;
use packets::structures::{BattleId, FileHash, PackageCategory, PackageId, RemotePlayerInfo};
use packets::{NetplayBufferItem, NetplayPacket, NetplayPacketData, NetplaySignal};
use std::collections::{HashMap, HashSet};
use std::pin::Pin;

const MAX_SILENCE: Duration = Duration::from_secs(3);
const HEARTBEAT_RATE: Duration = Duration::from_secs(1);

pub struct NetplayProps {
    /// Partially configured battle props, should only contain the local player and server sent encounter information
    pub battle_props: BattleProps,
    pub remote_players: Vec<RemotePlayerInfo>,
    pub fallback_address: String,
}

enum Event {
    ResolvedAddresses {
        players: Vec<(NetplayPacketSender, NetplayPacketReceiver)>,
    },
    Fallback {
        fallback: (NetplayPacketSender, NetplayPacketReceiver),
        received_hello: bool,
    },
}

#[derive(Default, Debug, PartialEq, Eq, Clone, Copy)]
enum ConnectionStage {
    #[default]
    ResolvingAddresses,
    FlushingFallback,
    ResolvingSpectators,
    SharingPackageList,
    WaitingToSharePackages,
    SharingPackages,
    Ready,
    Failed,
    Complete,
}

impl ConnectionStage {
    fn advance(&mut self) {
        *self = match self {
            ConnectionStage::ResolvingAddresses => ConnectionStage::FlushingFallback,
            ConnectionStage::FlushingFallback => ConnectionStage::ResolvingSpectators,
            ConnectionStage::ResolvingSpectators => ConnectionStage::SharingPackageList,
            ConnectionStage::SharingPackageList => ConnectionStage::WaitingToSharePackages,
            ConnectionStage::WaitingToSharePackages => ConnectionStage::SharingPackages,
            ConnectionStage::SharingPackages => ConnectionStage::Ready,
            ConnectionStage::Ready => ConnectionStage::Complete,
            ConnectionStage::Failed => ConnectionStage::Complete,
            ConnectionStage::Complete => ConnectionStage::Complete,
        };

        log::debug!("Connection Stage: {self:?}")
    }
}

#[derive(Default)]
struct ConnectionCheckPoints {
    ready_for_packages: bool,
    received_package_list: bool,
    ready: bool,
}

struct RemotePlayerConnection {
    player_setup: PlayerSetup,
    spectating: bool,
    checkpoints: ConnectionCheckPoints,
    last_message: Instant,
    package_load_map: HashMap<FileHash, PackageCategory>,
    requested_packages: Option<Vec<FileHash>>,
    send: Option<NetplayPacketSender>,
    receiver: Option<NetplayPacketReceiver>,
}

pub struct NetplayInitScene {
    stage: ConnectionStage,
    local_index: usize,
    battle_props: Option<BattleProps>,
    battle_id: BattleId,
    last_heartbeat: Instant,
    spectating: bool,
    missing_packages: HashSet<FileHash>,
    player_connections: Vec<RemotePlayerConnection>,
    last_fallback_instant: Instant,
    fallback_sender_receiver: Option<(NetplayPacketSender, NetplayPacketReceiver)>,
    event_receiver: flume::Receiver<Event>,
    ui_camera: Camera,
    sprite: Sprite,
    communication_future: Option<Pin<Box<dyn Future<Output = ()>>>>,
    start_instant: Instant,
    next_scene: NextScene,
}

impl NetplayInitScene {
    pub fn new(game_io: &GameIO, props: NetplayProps) -> Self {
        let NetplayProps {
            mut battle_props,
            remote_players,
            fallback_address,
        } = props;

        let battle_id = battle_props.comms.remote_id;

        let local_index = Self::resolve_local_index(&remote_players);
        let player_setup = &mut battle_props.meta.player_setups[0];
        player_setup.index = local_index;

        // log indices for deciphering logs
        log::debug!("Assigned player index {local_index}");

        let mut peers_string = String::new();

        for p in &remote_players {
            use std::fmt::Write;

            // starting with \n instead of using writeln
            // to avoid an extra newline when passing to ::debug!() later on
            let _ = write!(&mut peers_string, "\n{} {}", p.index, p.nickname);
        }

        if peers_string.is_empty() {
            log::debug!("0 peers")
        } else {
            log::debug!("{} peer(s):{peers_string}", remote_players.len());
        }

        // start connecting
        let globals = Globals::from_resources(game_io);
        let network = &globals.network;

        let remote_index_map: Vec<_> = remote_players.iter().map(|info| info.index).collect();
        let total_remote = remote_players.len();

        // build connection futures
        let mut remote_futures = Vec::with_capacity(total_remote + 1);

        if !globals.config.force_relay && remote_players.iter().all(|r| r.address.is_some()) {
            remote_futures.extend(
                remote_players
                    .iter()
                    .flat_map(|remote_player| remote_player.address)
                    .map(|address| network.subscribe_to_netplay(address.to_string())),
            )
        }

        remote_futures.push(network.subscribe_to_netplay(fallback_address));

        // build hole punching future
        let (event_sender, event_receiver) = flume::unbounded();

        let communication_future = async move {
            let results = futures::future::join_all(remote_futures).await;
            let mut senders_and_receivers: Vec<_> = results.into_iter().flatten().collect();
            let fallback_sender_receiver = senders_and_receivers.pop().unwrap();

            if total_remote == 0 {
                let _ = event_sender.send(Event::Fallback {
                    fallback: fallback_sender_receiver,
                    received_hello: true,
                });
                return;
            }

            if senders_and_receivers.len() < total_remote {
                log::info!("Using relay due to player preferences");

                let _ = event_sender.send(Event::Fallback {
                    fallback: fallback_sender_receiver,
                    received_hello: false,
                });
                return;
            }

            let status = punch_holes(
                local_index,
                &remote_index_map,
                &senders_and_receivers,
                &fallback_sender_receiver,
                battle_id,
            )
            .await;

            let event = match status {
                HolePunchStatus::Success => {
                    log::debug!("Hole punching successful");
                    Event::ResolvedAddresses {
                        players: senders_and_receivers,
                    }
                }
                HolePunchStatus::Failed { received_hello } => {
                    log::debug!("Hole punching failed");
                    Event::Fallback {
                        fallback: fallback_sender_receiver,
                        received_hello,
                    }
                }
            };

            let _ = event_sender.send(event);
        };

        let now = game_io.frame_start_instant();
        let remote_player_connections: Vec<_> = remote_players
            .into_iter()
            .map(
                |RemotePlayerInfo {
                     address: _,
                     index,
                     health,
                     base_health,
                     emotion,
                     nickname,
                 }| RemotePlayerConnection {
                    player_setup: PlayerSetup {
                        health,
                        base_health,
                        emotion,
                        nickname,
                        ..PlayerSetup::new_empty(index, false)
                    },
                    spectating: false,
                    checkpoints: Default::default(),
                    last_message: now,
                    package_load_map: HashMap::new(),
                    requested_packages: None,
                    send: None,
                    receiver: None,
                },
            )
            .collect();

        let mut sprite = (globals.assets).new_sprite(game_io, ResourcePaths::PIXEL);
        sprite.set_color(flash_color(game_io));

        Self {
            stage: Default::default(),
            local_index,
            battle_props: Some(battle_props),
            battle_id,
            last_heartbeat: game_io.frame_start_instant(),
            spectating: false,
            missing_packages: HashSet::new(),
            player_connections: remote_player_connections,
            last_fallback_instant: game_io.frame_start_instant(),
            fallback_sender_receiver: None,
            event_receiver,
            ui_camera: Camera::new_ui(game_io),
            sprite,
            communication_future: Some(Box::pin(communication_future)),
            start_instant: Instant::now(),
            next_scene: NextScene::None,
        }
    }

    fn resolve_local_index(remote_players: &[RemotePlayerInfo]) -> usize {
        let mut possible_indexes = Vec::from_iter(0..remote_players.len() + 1);

        for info in remote_players {
            if let Ok(p_index) = possible_indexes.binary_search(&info.index) {
                possible_indexes.remove(p_index);
            }
        }

        possible_indexes.pop().unwrap()
    }

    fn handle_heartbeat(&mut self) {
        let now = Instant::now();

        if now - self.last_heartbeat >= HEARTBEAT_RATE {
            self.last_heartbeat = now;

            self.broadcast(NetplayPacketData::Heartbeat);
        }
    }

    fn handle_packets(&mut self, game_io: &mut GameIO) {
        let mut players_disconnected = HashSet::new();

        if let Some((_, receiver)) = &self.fallback_sender_receiver {
            if receiver.is_disconnected() {
                log::error!("Fallback connection closed");
                self.stage = ConnectionStage::Failed;
                return;
            }

            if !receiver.is_empty() {
                self.last_fallback_instant = game_io.frame_start_instant();
            }

            if self.stage == ConnectionStage::FlushingFallback {
                // init relay connection,
                // flush packets every tick until we get a hello
                let hello = NetplayPacketData::Hello {
                    battle_id: self.battle_id,
                };

                let found_start = receiver.try_iter().any(|packet| packet.data == hello);

                if found_start {
                    // success
                    self.stage.advance();
                } else if game_io.frame_start_instant() - self.last_fallback_instant > MAX_SILENCE {
                    // timed out,
                    // try disconnecting from everyone
                    log::error!("Fallback silent, proceeding without peers");

                    for connection in &mut self.player_connections {
                        if connection.player_setup.connected {
                            connection.player_setup.connected = false;
                            players_disconnected.insert(connection.player_setup.index);
                        }
                    }

                    // refresh the connection
                    self.last_fallback_instant = game_io.frame_start_instant();

                    // advance stage
                    self.stage.advance();

                    // drop the fallback receiver to avoid reading ahead to a new battle
                    self.fallback_sender_receiver.take();
                }
            } else {
                // regular flow
                let receiver = receiver.clone();
                self.process_connection_packets(game_io, receiver);

                if game_io.frame_start_instant() - self.last_fallback_instant > MAX_SILENCE {
                    // remote must've disconnected in some edge case, avoid getting locked in here
                    log::error!("Relayed connection silent");
                    self.stage = ConnectionStage::Failed;
                    return;
                }

                // detect connection loss with other clients
                for connection in &mut self.player_connections {
                    if connection.checkpoints.ready || !connection.player_setup.connected {
                        continue;
                    }

                    if game_io.frame_start_instant() - connection.last_message > MAX_SILENCE {
                        connection.player_setup.connected = false;
                        players_disconnected.insert(connection.player_setup.index);
                    }
                }
            }
        } else {
            for i in 0..self.player_connections.len() {
                let Some(connection) = self.player_connections.get_mut(i) else {
                    // occurs when a previous iteration advances to ConnectionStage::Ready
                    // and consumes self.player_connections
                    break;
                };

                let Some(receiver) = &connection.receiver else {
                    continue;
                };

                if connection.player_setup.connected {
                    let lost_connection = receiver.is_disconnected()
                        || game_io.frame_start_instant() - connection.last_message > MAX_SILENCE;

                    if lost_connection {
                        connection.player_setup.connected = false;
                        players_disconnected.insert(connection.player_setup.index);
                        continue;
                    }
                }

                let receiver = receiver.clone();
                self.process_connection_packets(game_io, receiver);
            }
        }

        if players_disconnected.is_empty() {
            return;
        }

        // identify spectators early if we need to
        self.identify_spectators(game_io);

        // fail if the player that disconnected isn't spectating
        for connection in &self.player_connections {
            let index = connection.player_setup.index;

            if !players_disconnected.contains(&index) {
                continue;
            }

            if connection.spectating {
                log::debug!(
                    "Lost connection with spectator {index} ({})",
                    connection.player_setup.nickname
                );
                continue;
            }

            // fail entirely if this player is involved in the battle
            self.stage = ConnectionStage::Failed;
            log::error!(
                "Lost connection with player {index} ({})",
                connection.player_setup.nickname
            );
            break;
        }
    }

    fn process_connection_packets(
        &mut self,
        game_io: &mut GameIO,
        receiver: NetplayPacketReceiver,
    ) {
        while let Ok(packet) = receiver.try_recv() {
            self.handle_packet(game_io, packet);

            if matches!(
                self.stage,
                ConnectionStage::Failed | ConnectionStage::Complete
            ) {
                // avoid reading packets meant for the battle scene
                break;
            }
        }
    }

    fn handle_packet(&mut self, game_io: &mut GameIO, packet: NetplayPacket) {
        let index = packet.index;

        let Some(connection) = self
            .player_connections
            .iter_mut()
            .find(|connection| connection.player_setup.index == index)
        else {
            return;
        };

        connection.last_message = game_io.frame_start_instant();

        if !matches!(
            packet.data,
            NetplayPacketData::Buffer { .. } | NetplayPacketData::Heartbeat
        ) {
            let packet_name: &'static str = (&packet.data).into();
            log::debug!(
                "Received {packet_name} from {index} ({})",
                connection.player_setup.nickname
            );
        }

        match packet.data {
            NetplayPacketData::Hello { .. } => {
                // handled earlier
            }
            NetplayPacketData::HelloAck
            | NetplayPacketData::HolesPunched
            | NetplayPacketData::Heartbeat
            | NetplayPacketData::Pong { .. } => {
                // response unnecessary
            }
            NetplayPacketData::Ping { recipient } => {
                if self.local_index == recipient {
                    self.send(index, NetplayPacketData::Pong { sender: index });
                }
            }
            NetplayPacketData::Status { status } => {
                let label = if connection.spectating {
                    "Spectator"
                } else if !self.identified_spectators() {
                    "Unresolved"
                } else {
                    "Player"
                };

                log::debug!("Peer {index} ({label}): {status}");
            }
            NetplayPacketData::InputDelay { input_delay } => {
                let setup = &mut connection.player_setup;
                setup.buffer.clear();
                setup.buffer.set_delay(input_delay);
            }
            NetplayPacketData::PlayerSetup {
                player_package,
                script_enabled,
                cards,
                regular_card,
                recipes,
                blocks,
                drives,
                memories,
                input_delay,
                ..
            } => {
                let setup = &mut connection.player_setup;
                setup.package_id = player_package;
                setup.script_enabled = script_enabled;
                setup.deck.cards = cards
                    .into_iter()
                    .map(|(package_id, code)| Card { package_id, code })
                    .collect();
                setup.deck.regular_index = regular_card;
                setup.recipes = recipes;
                setup.blocks = blocks;
                setup.drives = drives;
                setup.memories = memories;
                setup.buffer.clear();
                setup.buffer.set_delay(input_delay);
            }
            NetplayPacketData::PackageList { packages } => {
                if !connection.spectating {
                    connection.checkpoints.received_package_list = true;

                    let globals = Globals::from_resources(game_io);

                    // track what needs to be loaded once downloaded
                    let load_list: Vec<_> = packages
                        .into_iter()
                        .filter(|(category, _, _)| *category != PackageCategory::Character)
                        .filter(|(category, id, hash)| {
                            globals
                                .package_or_fallback_info(*category, PackageNamespace::Local, id)
                                .map(|package_info| package_info.hash != *hash) // hashes differ
                                .unwrap_or(true) // non existent
                        })
                        .collect();

                    for (category, _, hash) in &load_list {
                        connection.package_load_map.insert(*hash, *category);
                    }

                    // track files we need to download
                    let missing_packages: Vec<_> = load_list
                        .into_iter()
                        .map(|(_, _, hash)| hash)
                        .filter(|hash| self.missing_packages.insert(*hash))
                        .collect();

                    // request missing packages, even if that list is empty
                    // allows other clients to advance to the next connection stage
                    self.send(
                        index,
                        NetplayPacketData::MissingPackages {
                            recipient_index: index,
                            list: missing_packages,
                        },
                    );
                }
            }
            NetplayPacketData::MissingPackages {
                recipient_index,
                list,
            } => {
                if self.local_index == recipient_index {
                    connection.requested_packages = Some(list);
                }
            }
            NetplayPacketData::ReadyForPackages => {
                connection.checkpoints.ready_for_packages = true;
            }
            NetplayPacketData::PackageZip { data } => {
                let hash = FileHash::hash(&data);

                log::debug!("Received zip for {hash}");

                if self.missing_packages.remove(&hash) {
                    let globals = Globals::from_resources(game_io);
                    let assets = &globals.assets;
                    assets.load_virtual_zip(game_io, hash, data);

                    let globals = Globals::from_resources_mut(game_io);

                    for connection in &mut self.player_connections {
                        if let Some(category) = connection.package_load_map.remove(&hash) {
                            let namespace =
                                PackageNamespace::Netplay(connection.player_setup.index as u8);
                            let optional_package =
                                globals.load_virtual_package(category, namespace, hash);

                            if let Some(package) = optional_package {
                                log::debug!(
                                    "Loaded {:?} for {}",
                                    package.id,
                                    connection.player_setup.index
                                );
                            }
                        }
                    }
                } else if self.fallback_sender_receiver.is_none() {
                    log::error!("Received data for package that wasn't requested: {hash}");
                    self.stage = ConnectionStage::Failed;
                }

                if !self.missing_packages.is_empty() {
                    log::debug!("Still missing {} packages", self.missing_packages.len());
                }
            }
            NetplayPacketData::Ready => {
                connection.checkpoints.ready = true;
                connection.checkpoints.ready_for_packages = true;
            }
            NetplayPacketData::Buffer { data, .. } => {
                self.identify_spectators(game_io);

                let Some(connection) = self
                    .player_connections
                    .iter_mut()
                    .find(|connection| connection.player_setup.index == index)
                else {
                    return;
                };

                if data.signals.contains(&NetplaySignal::Disconnect) {
                    if connection.spectating {
                        log::debug!(
                            "Spectator {index} ({}) disconnected, signals: {:?}",
                            connection.player_setup.nickname,
                            data.signals
                        );
                    } else {
                        log::info!(
                            "Player {index} ({}) disconnected, signals: {:?}",
                            connection.player_setup.nickname,
                            data.signals
                        );
                        self.stage = ConnectionStage::Failed;
                    }
                }

                connection.player_setup.buffer.push_last(data);
            }
            NetplayPacketData::LostPeer { .. } | NetplayPacketData::LostPeerSyncMessage { .. } => {
                let name: &'static str = (&packet.data).into();

                log::error!(
                    "Unexpected packet received during netplay init, received: {name} from {index}"
                );
            }
        }
    }

    fn send(&self, remote_index: usize, data: NetplayPacketData) {
        let packet = NetplayPacket {
            index: self.local_index,
            data,
        };

        if let Some((send, _)) = &self.fallback_sender_receiver {
            send(packet);
        } else {
            let connection = self
                .player_connections
                .iter()
                .find(|conn| conn.player_setup.index == remote_index);

            if let Some(send) = connection.and_then(|c| c.send.as_ref()) {
                send(packet);
            }
        }
    }

    fn broadcast(&self, data: NetplayPacketData) {
        let packet = NetplayPacket {
            index: self.local_index,
            data,
        };

        if let Some((send, _)) = &self.fallback_sender_receiver {
            send(packet);
        } else {
            for connection in &self.player_connections {
                if let Some(send) = connection.send.as_ref() {
                    send(packet.clone());
                }
            }
        }
    }

    fn identified_spectators(&self) -> bool {
        self.battle_props
            .as_ref()
            .is_some_and(|p| p.simulation_and_resources.is_some())
    }

    fn identify_spectators(&mut self, game_io: &GameIO) {
        if self.identified_spectators() {
            return;
        }

        let Some(props) = &mut self.battle_props else {
            return;
        };

        props.meta.player_count = self.player_connections.len() + 1;
        props.load_encounter(game_io);

        let Some((_, resources)) = &props.simulation_and_resources else {
            return;
        };

        let config = resources.config.borrow();

        for connection in &mut self.player_connections {
            if config.spectators.contains(&connection.player_setup.index) {
                connection.spectating = true;
                connection.checkpoints.received_package_list = true;
            }
        }

        let setups = &mut props.meta.player_setups;

        if config.spectators.contains(&self.local_index)
            && let Some(i) = setups.iter().position(|setup| setup.local)
        {
            // clear player setup to avoid desyncs while spectating from dependencies loading
            let setup = setups.remove(i);
            let mut replacement_setup = PlayerSetup::new_empty(setup.index, true);
            replacement_setup.buffer = setup.buffer;
            setups.push(replacement_setup);
        }

        self.spectating = config.spectators.contains(&self.local_index);
    }

    // spectators should be identified before calling this to reduce data sent
    fn broadcast_setup(&mut self, game_io: &GameIO) {
        let Some(props) = &self.battle_props else {
            return;
        };

        let Some(player_setup) = props.meta.player_setups.iter().find(|setup| setup.local) else {
            return;
        };

        if self.spectating {
            // spectators only need to share input delay
            self.broadcast(NetplayPacketData::InputDelay {
                input_delay: player_setup.buffer.delay(),
            });
            return;
        }

        let globals = Globals::from_resources(game_io);

        let packages = globals
            .package_dependency_iter(player_setup.direct_dependency_triplets(game_io))
            .iter()
            .map(|(package_info, _)| {
                (
                    package_info.category,
                    package_info.id.clone(),
                    package_info.hash,
                )
            })
            .collect();

        self.broadcast(NetplayPacketData::PackageList { packages });

        self.broadcast(NetplayPacketData::PlayerSetup {
            player_package: player_setup.package_id.clone(),
            script_enabled: player_setup.script_enabled,
            cards: (player_setup.deck.cards.iter().cloned())
                .map(|card| (card.package_id, card.code))
                .collect(),
            recipes: player_setup.recipes.clone(),
            regular_card: player_setup.deck.regular_index,
            blocks: player_setup.blocks.clone(),
            drives: player_setup.drives.clone(),
            memories: player_setup.memories.clone(),
            input_delay: player_setup.buffer.delay(),
        })
    }

    fn share_packages(&mut self, game_io: &GameIO) {
        if self.spectating {
            return;
        }

        let broadcasting = self.fallback_sender_receiver.is_some();
        let mod_cache_folder = ResourcePaths::mod_cache_folder();

        if broadcasting {
            // gathering all of the package requests and merging them to broadcast
            let mut pending_upload = HashSet::new();

            for connection in &mut self.player_connections {
                pending_upload.extend(connection.requested_packages.take().unwrap_or_default());
            }

            for hash in pending_upload {
                let assets = &Globals::from_resources(game_io).assets;

                let data = assets.virtual_zip_bytes(&hash).unwrap_or_else(|| {
                    let path = format!("{mod_cache_folder}{hash}.zip");

                    assets.binary(&path)
                });

                self.broadcast(NetplayPacketData::PackageZip { data });
            }

            return;
        }

        // send individually to each client
        for i in 0..self.player_connections.len() {
            let connection = &mut self.player_connections[i];
            let connection_index = connection.player_setup.index;

            for hash in connection.requested_packages.take().unwrap_or_default() {
                let assets = &Globals::from_resources(game_io).assets;

                let data = assets.virtual_zip_bytes(&hash).unwrap_or_else(|| {
                    let path = format!("{mod_cache_folder}{hash}.zip");

                    assets.binary(&path)
                });

                log::debug!("Sending {hash}");
                self.send(connection_index, NetplayPacketData::PackageZip { data });
            }
        }
    }

    fn check_peers(&mut self, f: impl FnMut(&RemotePlayerConnection) -> bool) -> bool {
        self.player_connections
            .iter()
            .filter(|c| c.player_setup.connected)
            .all(f)
    }

    fn finalize_peer_dependency_trees(&self, game_io: &mut GameIO) {
        log::info!("Finalizing peer dependency trees");

        let mut work_list: Vec<PackageId> = Default::default();
        let mut reverse_dependency_map: HashMap<PackageId, Vec<(PackageCategory, PackageId)>> =
            Default::default();

        for connection in self.player_connections.iter() {
            let index = connection.player_setup.index;

            if index == self.local_index {
                continue;
            }

            let player_ns = PackageNamespace::Netplay(index as u8);

            // build worklist
            let globals = Globals::from_resources(game_io);
            work_list.extend(globals.packages(player_ns).map(|info| info.id.clone()));

            if work_list.is_empty() {
                // avoid unnecessary work
                continue;
            }

            // resolve dependency map
            let triplet_iter = connection.player_setup.direct_dependency_triplets(game_io);

            for (info, _) in globals.package_dependency_iter(triplet_iter) {
                if info.parent_package.is_some() || info.namespace == player_ns {
                    continue;
                }

                for (_, id) in &info.requirements {
                    let dependents = reverse_dependency_map.entry(id.clone()).or_default();
                    dependents.push((info.category, info.id.clone()));
                }
            }

            // reload anything depending on these mods in the private namespace
            let globals = Globals::from_resources_mut(game_io);

            while let Some(id) = work_list.pop() {
                let Some(dependents) = reverse_dependency_map.remove(&id) else {
                    continue;
                };

                for (category, id) in &dependents {
                    log::info!("Reloading {id} in {player_ns:?}");

                    let Some(old_info) = globals.package_or_fallback_info(*category, player_ns, id)
                    else {
                        continue;
                    };

                    if old_info.namespace == player_ns {
                        // already loaded
                        continue;
                    }

                    let base_path = old_info.base_path.clone();
                    let Some(new_info) = globals.load_package(*category, player_ns, &base_path)
                    else {
                        continue;
                    };

                    let child_packages: Vec<_> = new_info.child_packages().collect();

                    globals.character_packages.load_child_packages(
                        &mut globals.string_interner,
                        player_ns,
                        child_packages,
                    );
                }

                work_list.extend(dependents.into_iter().map(|(_, id)| id));
            }

            work_list.clear();
            reverse_dependency_map.clear();
        }
    }

    fn handle_stage(&mut self, game_io: &mut GameIO) {
        match self.stage {
            ConnectionStage::ResolvingAddresses
            | ConnectionStage::FlushingFallback
            | ConnectionStage::Complete => {}
            ConnectionStage::ResolvingSpectators => {
                // identify spectators when the transition ends to avoid loading hiccups
                // identification might happen early if a player disconnects
                let identified_spectators = self.identified_spectators();

                if identified_spectators || !game_io.is_in_transition() {
                    self.stage.advance();
                    self.identify_spectators(game_io);
                    self.broadcast_setup(game_io);
                }
            }
            ConnectionStage::SharingPackageList => {
                let spectating = self.spectating;

                if self.check_peers(|c| {
                    (spectating || c.requested_packages.is_some())
                        && c.checkpoints.received_package_list
                }) {
                    self.stage.advance();
                    self.broadcast(NetplayPacketData::ReadyForPackages);
                }
            }
            ConnectionStage::WaitingToSharePackages => {
                if self.check_peers(|c| c.checkpoints.ready_for_packages) {
                    self.stage.advance();
                    self.share_packages(game_io);
                }
            }
            ConnectionStage::SharingPackages => {
                if self.missing_packages.is_empty() && !game_io.is_in_transition() {
                    self.stage.advance();
                    self.broadcast(NetplayPacketData::Ready);
                }
            }
            ConnectionStage::Ready => {
                if self.check_peers(|c| c.checkpoints.ready) {
                    self.finalize_peer_dependency_trees(game_io);

                    let globals = Globals::from_resources_mut(game_io);

                    // clean up zips
                    globals.assets.remove_unused_virtual_zips();
                    globals.string_interner.sweep();

                    let mut props = self.battle_props.take().unwrap();

                    // set up other players
                    for mut connection in std::mem::take(&mut self.player_connections) {
                        let setup = connection.player_setup;
                        let index = setup.index;

                        if !connection.spectating {
                            let namespace = PackageNamespace::Netplay(setup.index as u8);
                            let package = globals
                                .player_packages
                                .package_or_fallback(namespace, &setup.package_id);

                            if package.is_none() {
                                log::error!(
                                    "Never received player package ({}) for player {}",
                                    setup.package_id,
                                    index
                                );
                                self.stage = ConnectionStage::Failed;
                                // put the props back so ConnectionStage::Failed can access the statistics callback
                                self.battle_props = Some(props);
                                return;
                            }
                        }

                        props.meta.player_setups.push(setup);

                        if let Some(send) = connection.send.take() {
                            props.comms.senders.push((Some(index), send));
                        }

                        if let Some(receiver) = connection.receiver.take() {
                            props.comms.receivers.push((Some(index), receiver));
                        }
                    }

                    if let Some((send, receiver)) = self.fallback_sender_receiver.take() {
                        props.comms.senders.push((None, send));
                        props.comms.receivers.push((None, receiver));
                    }

                    // create scene
                    let battle_scene = BattleScene::new(game_io, props);
                    let hold_duration = crate::transitions::BATTLE_HOLD_DURATION
                        .checked_sub(self.start_instant.elapsed())
                        .unwrap_or_default();

                    let color = flash_color(game_io);
                    let scene =
                        HoldColorScene::new(game_io, color, hold_duration, move |game_io| {
                            let transition = crate::transitions::new_battle(game_io);
                            NextScene::new_swap(battle_scene).with_transition(transition)
                        });

                    let transition = crate::transitions::new_battle(game_io);
                    self.next_scene = NextScene::new_swap(scene).with_transition(transition);
                    self.stage.advance();
                }
            }
            ConnectionStage::Failed => {
                if !game_io.is_in_transition() {
                    // let other players know we're giving up on them
                    self.broadcast(NetplayPacketData::Buffer {
                        data: NetplayBufferItem {
                            pressed: Vec::new(),
                            signals: vec![NetplaySignal::Disconnect],
                        },
                        frame_time: 0.0,
                    });

                    // make sure the statistics callback gets called
                    if let Some(props) = self.battle_props.take()
                        && let Some(callback) = props.statistics_callback
                    {
                        callback(None);
                    }

                    // move on
                    let transition = crate::transitions::new_battle_pop(game_io);
                    self.next_scene = NextScene::new_pop().with_transition(transition);
                    self.stage.advance();
                }
            }
        }
    }

    fn refresh_connections(&mut self, game_io: &GameIO) {
        for connection in &mut self.player_connections {
            connection.last_message = game_io.frame_start_instant();
        }
    }
}

impl Scene for NetplayInitScene {
    fn next_scene(&mut self) -> &mut NextScene {
        &mut self.next_scene
    }

    fn enter(&mut self, game_io: &mut GameIO) {
        let globals = Globals::from_resources_mut(game_io);

        globals.audio.stop_music();
        globals.audio.play_sound(&globals.sfx.battle_transition);

        let loaded_namespaces = globals
            .namespaces()
            .filter(|ns| ns.is_netplay())
            .collect::<Vec<_>>();

        for namespace in loaded_namespaces {
            globals.remove_namespace(namespace);
        }

        if let Some(future) = self.communication_future.take() {
            game_io.spawn_local_task(future).detach();
        }
    }

    fn update(&mut self, game_io: &mut GameIO) {
        let prev_stage = self.stage;

        while let Ok(event) = self.event_receiver.try_recv() {
            match event {
                Event::ResolvedAddresses { players } => {
                    self.refresh_connections(game_io);

                    for (i, (send, receiver)) in players.into_iter().enumerate() {
                        let connection = &mut self.player_connections[i];
                        connection.send = Some(send);
                        connection.receiver = Some(receiver);
                    }

                    self.stage.advance();
                    // skip flushing fallback
                    self.stage.advance();
                }
                Event::Fallback {
                    fallback,
                    received_hello,
                } => {
                    // send a hello message on the fallback channel to force wait timers on other players to end
                    // also allows the server to know we'd also like to use it as a relay
                    fallback.0(NetplayPacket {
                        index: self.local_index,
                        data: NetplayPacketData::Hello {
                            battle_id: self.battle_id,
                        },
                    });

                    self.refresh_connections(game_io);

                    self.last_fallback_instant = game_io.frame_start_instant();
                    self.fallback_sender_receiver = Some(fallback);
                    self.stage.advance();

                    if received_hello {
                        self.stage.advance();
                    }
                }
            }
        }

        if !matches!(self.stage, ConnectionStage::Failed) {
            self.handle_heartbeat();
            self.handle_packets(game_io);
        }

        self.handle_stage(game_io);

        if self.stage != prev_stage {
            println!("Advancing to stage: {:?}", self.stage);

            let status = format!("{:?}", self.stage);
            self.broadcast(NetplayPacketData::Status { status });
        }
    }

    fn draw(&mut self, game_io: &mut GameIO, render_pass: &mut RenderPass) {
        let mut sprite_queue =
            SpriteColorQueue::new(game_io, &self.ui_camera, SpriteColorMode::Multiply);

        self.sprite.set_size(RESOLUTION_F);
        sprite_queue.draw_sprite(&self.sprite);

        render_pass.consume_queue(sprite_queue);
    }
}

enum HolePunchStatus {
    Success,
    Failed { received_hello: bool },
}

async fn punch_holes(
    local_index: usize,
    remote_index_map: &[usize],
    senders_and_receivers: &[(NetplayPacketSender, NetplayPacketReceiver)],
    fallback_sender_receiver: &(NetplayPacketSender, NetplayPacketReceiver),
    battle_id: BattleId,
) -> HolePunchStatus {
    use futures::StreamExt;

    for (send, _) in senders_and_receivers {
        send(NetplayPacket {
            index: local_index,
            data: NetplayPacketData::Hello { battle_id },
        });
    }

    let skip_filter = |packet: &NetplayPacket| {
        // skip non hello packets as those are leftovers from a previous match
        let out =
            !matches!(packet.data, NetplayPacketData::Hello { battle_id: id } if id == battle_id);
        async move { out }
    };

    // expecting the first message from everyone to be Hello and the second is a HelloAck
    let hello_streams = senders_and_receivers
        .iter()
        .map(|(_, receiver)| Box::pin(receiver.stream().skip_while(skip_filter).take(3)));

    let mut hello_stream = futures::stream::select_all(hello_streams);
    let mut total_responses = 0;
    let mut total_ready = 0;
    let total_expected = senders_and_receivers.len();

    // if we receive anything from the fallback future we'll switch to it
    let fallback_stream = fallback_sender_receiver.1.stream().skip_while(skip_filter);

    // a short amount of time for responses
    let timer = smol::Timer::interval(Duration::from_secs(2)).fuse();
    let mut refreshed = false;
    futures::pin_mut!(fallback_stream, timer);

    loop {
        futures::select! {
            packet = hello_stream.select_next_some() => {
                let packet_name: &'static str = (&packet.data).into();
                log::debug!("Received {packet_name} from {}", packet.index);

                match packet.data {
                    NetplayPacketData::Hello { battle_id: id } => {
                        if id == battle_id && let Some(slice_index) = remote_index_map.iter().position(|i| *i == packet.index) {
                            log::debug!("Sending HelloAck");

                            let send = &senders_and_receivers[slice_index].0;
                            send(NetplayPacket {
                                index: local_index,
                                data: NetplayPacketData::HelloAck
                            });
                        }
                    }
                    NetplayPacketData::HelloAck => {
                        total_responses += 1;

                        if total_responses == total_expected {
                            // looks like we're able to communicate with everyone
                            // now we need to see if our peers can also communicate with each other
                            refreshed = true;

                            for (send, _) in senders_and_receivers {
                                send(NetplayPacket {
                                    index: local_index,
                                    data: NetplayPacketData::HolesPunched
                                });
                            }
                        }
                    }
                    NetplayPacketData::HolesPunched => {
                        total_ready += 1;

                        if total_ready == total_expected {
                            // everyone was able to connect
                            return HolePunchStatus::Success;
                        }
                    }
                    _ => {
                        let name: &'static str = (&packet.data).into();
                        let index = packet.index;

                        log::error!("Received unexpected packet during hole punching: {name} from {index}");
                    }
                }
            }
            packet = fallback_stream.select_next_some() => {
                if let NetplayPacketData::Hello { battle_id: id } = packet.data && id == battle_id {
                    log::debug!("Received Hello through fallback channel");
                    return HolePunchStatus::Failed { received_hello: true };
                }
            }
            _ = timer.select_next_some() => {
                if !refreshed {
                    // out of time, we'll assume hole punching failed
                    log::debug!("Hole punch timer exhausted");
                    return HolePunchStatus::Failed { received_hello: false };
                }
                refreshed = false;
            }
        }
    }
}
