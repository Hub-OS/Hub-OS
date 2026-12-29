use super::restrictions::Restrictions;
use crate::args::Args;
use crate::battle::BattleMeta;
use crate::lua_api::BattleLuaApi;
use crate::packages::*;
use crate::render::ui::{GlyphAtlas, PackageListing};
use crate::render::{
    BackgroundPipeline, MapPipeline, PostProcessAdjust, PostProcessAdjustConfig,
    PostProcessColorBlindness, PostProcessGhosting, SpritePipelineCollection,
};
use crate::requests::request_package_hashes;
use crate::resources::*;
use crate::saves::{BattleRecording, Config, GlobalSave, InternalResolution, RecordedPreview};
use framework::prelude::*;
use packets::address_parsing::uri_encode;
use packets::structures::FileHash;
use std::collections::HashSet;
use std::sync::Arc;

pub struct Globals {
    pub string_interner: StringInterner,
    pub config: Config,
    pub editing_config: bool,
    pub editing_virtual_gamepad: bool,
    pub internal_resolution: InternalResolution,
    pub snap_resize: bool,
    pub post_process_adjust_config: PostProcessAdjustConfig,
    pub post_process_ghosting: f32,
    pub post_process_color_blindness: u8,
    pub global_save: GlobalSave,
    pub restrictions: Restrictions,
    pub card_recipes: CardRecipes,
    pub element_map: ElementMap,
    pub player_packages: PackageManager<PlayerPackage>,
    pub card_packages: PackageManager<CardPackage>,
    pub encounter_packages: PackageManager<EncounterPackage>,
    pub character_packages: PackageManager<CharacterPackage>,
    pub augment_packages: PackageManager<AugmentPackage>,
    pub element_packages: PackageManager<ElementPackage>,
    pub status_packages: PackageManager<StatusPackage>,
    pub tile_state_packages: PackageManager<TileStatePackage>,
    pub library_packages: PackageManager<LibraryPackage>,
    pub resource_packages: PackageManager<ResourcePackage>,
    pub battle_api: BattleLuaApi,

    // translations
    pub translations: Translations,

    // recording
    pub battle_recording: Option<(BattleMeta, BattleRecording, RecordedPreview)>,

    // sounds
    pub audio: AudioManager,
    pub music: GlobalMusic,
    pub sfx: Box<GlobalSfx>,

    // assets
    pub assets: LocalAssetManager,
    pub glyph_atlas: Arc<GlyphAtlas>,

    // shaders
    pub sprite_pipeline_collection: SpritePipelineCollection,
    pub background_pipeline: BackgroundPipeline,
    pub background_sampler: Arc<TextureSampler>,
    pub map_pipeline: MapPipeline,

    // input emulation
    pub emulated_input: EmulatedInput,

    // networking
    pub network: Network,
    pub connected_to_server: bool,

    // debug
    pub debug_visible: bool,
    pub record_rollbacks: bool,
    pub replay_rollbacks: bool,
}

impl Globals {
    pub fn new(
        game_io: &mut GameIO,
        mut args: Args,
        assets: LocalAssetManager,
        global_save: GlobalSave,
        resource_packages: PackageManager<ResourcePackage>,
        string_interner: StringInterner,
    ) -> Self {
        // load config
        let config = Config::load(&assets);
        let music_volume = config.music_volume();
        let sfx_volume = config.sfx_volume();

        let audio = AudioManager::new(&config.audio_device)
            .with_music_volume(music_volume)
            .with_sfx_volume(sfx_volume);

        let window = game_io.window_mut();
        window.set_fullscreen(config.fullscreen);
        window.set_integer_scaling(config.integer_scaling);

        if config.lock_aspect_ratio {
            // lock to an initial size, more logic will occur in SupportingService
            window.lock_resolution(RESOLUTION);
        }

        let internal_resolution = config.internal_resolution;
        let snap_resize = config.snap_resize;
        let post_process_adjust_config = PostProcessAdjustConfig::from_config(&config);
        let post_process_ghosting = config.ghosting as f32 * 0.01;
        let post_process_color_blindness = config.color_blindness;

        let enable_adjustment = post_process_adjust_config.should_enable();
        let enable_ghosting = config.ghosting > 0;
        let enable_color_blindness =
            config.color_blindness < PostProcessColorBlindness::TOTAL_OPTIONS;

        game_io.set_post_process_enabled::<PostProcessAdjust>(enable_adjustment);
        game_io.set_post_process_enabled::<PostProcessGhosting>(enable_ghosting);
        game_io.set_post_process_enabled::<PostProcessColorBlindness>(enable_color_blindness);

        let translations = Translations::new(&config);

        args.ipv4_only |= config.ipv4_only;

        if args.ipv4_only {
            let warning = translations.translate("config-ipv4-only-launch-warning");
            log::warn!("{warning}");
        }

        Self {
            string_interner,
            config,
            editing_config: false,
            editing_virtual_gamepad: false,
            internal_resolution,
            snap_resize,
            post_process_adjust_config,
            post_process_ghosting,
            post_process_color_blindness,
            global_save,
            restrictions: Restrictions::default(),
            card_recipes: CardRecipes::default(),
            element_map: Default::default(),
            player_packages: PackageManager::new(PackageCategory::Player),
            card_packages: PackageManager::new(PackageCategory::Card),
            encounter_packages: PackageManager::new(PackageCategory::Encounter),
            character_packages: PackageManager::new(PackageCategory::Character),
            augment_packages: PackageManager::new(PackageCategory::Augment),
            element_packages: PackageManager::new(PackageCategory::Element),
            status_packages: PackageManager::new(PackageCategory::Status),
            tile_state_packages: PackageManager::new(PackageCategory::TileState),
            library_packages: PackageManager::new(PackageCategory::Library),
            resource_packages,
            battle_api: BattleLuaApi::new(),

            // translations
            translations,

            // recording
            battle_recording: None,

            // sounds
            audio,
            music: GlobalMusic::default(),
            sfx: Box::default(),

            // assets
            glyph_atlas: Arc::new(GlyphAtlas::new_default(game_io, &assets)),
            assets,

            // shaders
            sprite_pipeline_collection: SpritePipelineCollection::new(game_io),
            background_pipeline: BackgroundPipeline::new(game_io),
            background_sampler: TextureSampler::new(
                game_io,
                SamplingFilter::Nearest,
                EdgeSampling::Repeat,
            ),
            map_pipeline: MapPipeline::new(game_io),

            // input emulation
            emulated_input: EmulatedInput::default(),

            // networking
            network: Network::new(&args),
            connected_to_server: false,

            // debug
            debug_visible: false,
            record_rollbacks: args.record_rollbacks,
            replay_rollbacks: args.replay_rollbacks,
        }
    }

    pub fn from_resources(game_io: &GameIO) -> &Self {
        game_io.resource::<Globals>().unwrap()
    }

    pub fn from_resources_mut(game_io: &mut GameIO) -> &mut Self {
        game_io.resource_mut::<Globals>().unwrap()
    }

    pub fn translate(&self, text_key: &str) -> String {
        self.translations.translate(text_key)
    }

    pub fn translate_with_args(&self, text_key: &str, args: TranslationArgs) -> String {
        self.translations.translate_with_args(text_key, args)
    }

    pub fn try_translate(&self, text_key: &str) -> Option<String> {
        self.translations.try_translate(text_key)
    }

    pub fn try_translate_with_args(&self, text_key: &str, args: TranslationArgs) -> Option<String> {
        self.translations.try_translate_with_args(text_key, args)
    }

    pub fn packages(&self, namespace: PackageNamespace) -> impl Iterator<Item = &PackageInfo> {
        macro_rules! map_to_info {
            ($package_manager:expr) => {
                $package_manager
                    .packages(namespace)
                    .map(|package| &package.package_info)
            };
        }

        map_to_info!(self.augment_packages)
            .chain(map_to_info!(self.card_packages))
            .chain(map_to_info!(self.encounter_packages))
            .chain(map_to_info!(self.library_packages))
            .chain(map_to_info!(self.player_packages))
            .chain(map_to_info!(self.character_packages))
            .chain(map_to_info!(self.element_packages))
            .chain(map_to_info!(self.status_packages))
            .chain(map_to_info!(self.tile_state_packages))
            .chain(map_to_info!(self.resource_packages))
    }

    pub fn load_virtual_package(
        &mut self,
        category: PackageCategory,
        namespace: PackageNamespace,
        hash: FileHash,
    ) -> Option<&PackageInfo> {
        let package_info = match category {
            PackageCategory::Augment => self.augment_packages.load_virtual_package(
                &mut self.string_interner,
                &self.assets,
                namespace,
                hash,
            ),
            PackageCategory::Card => {
                let mut package_info = self.card_packages.load_virtual_package(
                    &mut self.string_interner,
                    &self.assets,
                    namespace,
                    hash,
                );

                // load recipes
                if let Some(info) = package_info {
                    let id = info.id.clone();
                    let package = self.card_packages.package(namespace, &id).unwrap();
                    self.card_recipes.load_from_package(namespace, package);

                    package_info = self
                        .card_packages
                        .package(namespace, &id)
                        .map(|p| p.package_info());
                }

                package_info
            }
            PackageCategory::Encounter => self.encounter_packages.load_virtual_package(
                &mut self.string_interner,
                &self.assets,
                namespace,
                hash,
            ),
            PackageCategory::Library => self.library_packages.load_virtual_package(
                &mut self.string_interner,
                &self.assets,
                namespace,
                hash,
            ),
            PackageCategory::Player => self.player_packages.load_virtual_package(
                &mut self.string_interner,
                &self.assets,
                namespace,
                hash,
            ),
            PackageCategory::Character => {
                log::error!("Attempt to load Character package");
                None
            }
            PackageCategory::Resource => {
                log::error!("Attempt to load virtual Resource package");
                None
            }
            PackageCategory::Element => self.element_packages.load_virtual_package(
                &mut self.string_interner,
                &self.assets,
                namespace,
                hash,
            ),
            PackageCategory::Status => self.status_packages.load_virtual_package(
                &mut self.string_interner,
                &self.assets,
                namespace,
                hash,
            ),
            PackageCategory::TileState => self.tile_state_packages.load_virtual_package(
                &mut self.string_interner,
                &self.assets,
                namespace,
                hash,
            ),
        }?;

        // load child packages
        // character packages are the only child packages for now
        let child_packages: Vec<_> = package_info.child_packages().collect();
        let id = package_info.id.clone();

        self.character_packages.load_child_packages(
            &mut self.string_interner,
            namespace,
            child_packages,
        );

        self.package_info(category, namespace, &id)
    }

    pub fn load_package(
        &mut self,
        category: PackageCategory,
        namespace: PackageNamespace,
        path: &str,
    ) -> Option<&PackageInfo> {
        let package_info = match category {
            PackageCategory::Augment => self.augment_packages.load_package(
                &mut self.string_interner,
                &self.assets,
                namespace,
                path,
            ),
            PackageCategory::Card => {
                let mut package_info = self.card_packages.load_package(
                    &mut self.string_interner,
                    &self.assets,
                    namespace,
                    path,
                );

                // load recipes
                if let Some(info) = package_info {
                    let id = info.id.clone();
                    let package = self.card_packages.package(namespace, &id).unwrap();
                    self.card_recipes.load_from_package(namespace, package);

                    package_info = self
                        .card_packages
                        .package(namespace, &id)
                        .map(|p| p.package_info());
                }

                package_info
            }
            PackageCategory::Encounter => self.encounter_packages.load_package(
                &mut self.string_interner,
                &self.assets,
                namespace,
                path,
            ),
            PackageCategory::Library => self.library_packages.load_package(
                &mut self.string_interner,
                &self.assets,
                namespace,
                path,
            ),
            PackageCategory::Player => self.player_packages.load_package(
                &mut self.string_interner,
                &self.assets,
                namespace,
                path,
            ),
            PackageCategory::Character => {
                log::error!("Attempt to load Character package");
                None
            }
            PackageCategory::Resource => self.resource_packages.load_package(
                &mut self.string_interner,
                &self.assets,
                namespace,
                path,
            ),
            PackageCategory::Element => self.element_packages.load_package(
                &mut self.string_interner,
                &self.assets,
                namespace,
                path,
            ),
            PackageCategory::Status => self.status_packages.load_package(
                &mut self.string_interner,
                &self.assets,
                namespace,
                path,
            ),
            PackageCategory::TileState => self.tile_state_packages.load_package(
                &mut self.string_interner,
                &self.assets,
                namespace,
                path,
            ),
        }?;

        // load child packages
        // character packages are the only child packages for now
        let child_packages: Vec<_> = package_info.child_packages().collect();
        let id = package_info.id.clone();

        self.character_packages.load_child_packages(
            &mut self.string_interner,
            namespace,
            child_packages,
        );

        self.package_info(category, namespace, &id)
    }

    pub fn unload_package(
        &mut self,
        category: PackageCategory,
        namespace: PackageNamespace,
        id: &PackageId,
    ) {
        let Some(package_info) = self.package_info(category, namespace, id) else {
            return;
        };

        // get child packages before unloading
        // character packages are the only child packages for now
        let child_packages: Vec<_> = package_info.child_packages().collect();

        match category {
            PackageCategory::Augment => {
                self.augment_packages
                    .unload_package(&self.assets, namespace, id);
            }
            PackageCategory::Card => {
                self.card_recipes.remove_associated(namespace, id);

                self.card_packages
                    .unload_package(&self.assets, namespace, id);
            }
            PackageCategory::Encounter => {
                self.encounter_packages
                    .unload_package(&self.assets, namespace, id);
            }
            PackageCategory::Library => {
                self.library_packages
                    .unload_package(&self.assets, namespace, id);
            }
            PackageCategory::Player => {
                self.player_packages
                    .unload_package(&self.assets, namespace, id);
            }
            PackageCategory::Character => {
                self.character_packages
                    .unload_package(&self.assets, namespace, id);
            }
            PackageCategory::Resource => {
                self.resource_packages
                    .unload_package(&self.assets, namespace, id);
            }
            PackageCategory::Element => {
                self.element_packages
                    .unload_package(&self.assets, namespace, id);
            }
            PackageCategory::Status => {
                self.status_packages
                    .unload_package(&self.assets, namespace, id);
            }
            PackageCategory::TileState => {
                self.tile_state_packages
                    .unload_package(&self.assets, namespace, id);
            }
        }

        // unload child packages
        for child_package in child_packages {
            let id = &child_package.id;

            self.character_packages
                .unload_package(&self.assets, namespace, id);
        }
    }

    // returns package info, and the namespace the package should be loaded with
    pub fn package_dependency_iter<I>(&self, iter: I) -> Vec<(&PackageInfo, PackageNamespace)>
    where
        I: IntoIterator<Item = (PackageCategory, PackageNamespace, PackageId)>,
    {
        let mut resolved = HashSet::new();

        let mut is_unresolved = move |triplet: &(PackageCategory, PackageNamespace, PackageId)| {
            resolved.insert(triplet.clone())
        };

        let resolve =
            |(package_category, ns, id): (PackageCategory, PackageNamespace, PackageId)| {
                Some((
                    self.package_or_fallback_info(package_category, ns, &id)?,
                    ns,
                ))
            };

        let mut package_infos = Vec::new();
        let mut prev_package_infos: Vec<_> = iter
            .into_iter()
            .filter(&mut is_unresolved)
            .flat_map(resolve)
            .collect();

        // loop until requirements are satisfied
        while !prev_package_infos.is_empty() {
            let latest_package_infos: Vec<_> = prev_package_infos
                .iter()
                .flat_map(|(package_info, ns)| {
                    package_info
                        .requirements
                        .iter()
                        .map(move |(category, id)| (*category, *ns, id.clone()))
                })
                .filter(&mut is_unresolved)
                .flat_map(resolve)
                .collect();

            package_infos.extend(prev_package_infos);
            prev_package_infos = latest_package_infos;
        }

        package_infos
    }

    pub fn package_info(
        &self,
        category: PackageCategory,
        namespace: PackageNamespace,
        id: &PackageId,
    ) -> Option<&PackageInfo> {
        match category {
            PackageCategory::Encounter => self
                .encounter_packages
                .package(namespace, id)
                .map(|package| package.package_info()),
            PackageCategory::Augment => self
                .augment_packages
                .package(namespace, id)
                .map(|package| package.package_info()),
            PackageCategory::Card => self
                .card_packages
                .package(namespace, id)
                .map(|package| package.package_info()),
            PackageCategory::Character => self
                .character_packages
                .package(namespace, id)
                .map(|package| package.package_info()),
            PackageCategory::Library => self
                .library_packages
                .package(namespace, id)
                .map(|package| package.package_info()),
            PackageCategory::Player => self
                .player_packages
                .package(namespace, id)
                .map(|package| package.package_info()),
            PackageCategory::Resource => self
                .resource_packages
                .package(namespace, id)
                .map(|package| package.package_info()),
            PackageCategory::Element => self
                .element_packages
                .package(namespace, id)
                .map(|package| package.package_info()),
            PackageCategory::Status => self
                .status_packages
                .package(namespace, id)
                .map(|package| package.package_info()),
            PackageCategory::TileState => self
                .tile_state_packages
                .package(namespace, id)
                .map(|package| package.package_info()),
        }
    }

    pub fn package_or_fallback_info(
        &self,
        category: PackageCategory,
        namespace: PackageNamespace,
        id: &PackageId,
    ) -> Option<&PackageInfo> {
        match category {
            PackageCategory::Encounter => self
                .encounter_packages
                .package_or_fallback(namespace, id)
                .map(|package| package.package_info()),
            PackageCategory::Augment => self
                .augment_packages
                .package_or_fallback(namespace, id)
                .map(|package| package.package_info()),
            PackageCategory::Card => self
                .card_packages
                .package_or_fallback(namespace, id)
                .map(|package| package.package_info()),
            PackageCategory::Character => self
                .character_packages
                .package_or_fallback(namespace, id)
                .map(|package| package.package_info()),
            PackageCategory::Library => self
                .library_packages
                .package_or_fallback(namespace, id)
                .map(|package| package.package_info()),
            PackageCategory::Player => self
                .player_packages
                .package_or_fallback(namespace, id)
                .map(|package| package.package_info()),
            PackageCategory::Resource => self
                .resource_packages
                .package_or_fallback(namespace, id)
                .map(|package| package.package_info()),
            PackageCategory::Element => self
                .element_packages
                .package_or_fallback(namespace, id)
                .map(|package| package.package_info()),
            PackageCategory::Status => self
                .status_packages
                .package_or_fallback(namespace, id)
                .map(|package| package.package_info()),
            PackageCategory::TileState => self
                .tile_state_packages
                .package_or_fallback(namespace, id)
                .map(|package| package.package_info()),
        }
    }

    pub fn create_package_listing(
        &self,
        category: PackageCategory,
        id: &PackageId,
    ) -> Option<PackageListing> {
        let namespace = PackageNamespace::Local;

        match category {
            PackageCategory::Encounter => self
                .encounter_packages
                .package(namespace, id)
                .map(|package| package.create_package_listing()),
            PackageCategory::Augment => self
                .augment_packages
                .package(namespace, id)
                .map(|package| package.create_package_listing()),
            PackageCategory::Card => self
                .card_packages
                .package(namespace, id)
                .map(|package| package.create_package_listing()),
            PackageCategory::Character => self
                .character_packages
                .package(namespace, id)
                .map(|package| package.create_package_listing()),
            PackageCategory::Library => self
                .library_packages
                .package(namespace, id)
                .map(|package| package.create_package_listing()),
            PackageCategory::Player => self
                .player_packages
                .package(namespace, id)
                .map(|package| package.create_package_listing()),
            PackageCategory::Resource => self
                .resource_packages
                .package(namespace, id)
                .map(|package| package.create_package_listing()),
            PackageCategory::Element => self
                .element_packages
                .package(namespace, id)
                .map(|package| package.create_package_listing()),
            PackageCategory::Status => self
                .status_packages
                .package(namespace, id)
                .map(|package| package.create_package_listing()),
            PackageCategory::TileState => self
                .tile_state_packages
                .package(namespace, id)
                .map(|package| package.create_package_listing()),
        }
    }

    pub fn namespaces(&self) -> impl Iterator<Item = PackageNamespace> + '_ {
        let mut namespace_set = HashSet::new();

        self.library_packages
            .namespaces()
            .chain(self.augment_packages.namespaces())
            .chain(self.encounter_packages.namespaces())
            .chain(self.card_packages.namespaces())
            .chain(self.character_packages.namespaces())
            .chain(self.player_packages.namespaces())
            .chain(self.library_packages.namespaces())
            .chain(self.status_packages.namespaces())
            .chain(self.tile_state_packages.namespaces())
            .chain(self.element_packages.namespaces())
            .filter(move |ns| namespace_set.insert(*ns))
    }

    pub fn remove_namespace(&mut self, namespace: PackageNamespace) {
        self.card_recipes.remove_namespace(namespace);

        self.augment_packages
            .remove_namespace(&self.assets, namespace);

        self.encounter_packages
            .remove_namespace(&self.assets, namespace);

        self.card_packages.remove_namespace(&self.assets, namespace);

        self.character_packages
            .remove_namespace(&self.assets, namespace);

        self.library_packages
            .remove_namespace(&self.assets, namespace);

        self.player_packages
            .remove_namespace(&self.assets, namespace);

        self.resource_packages
            .remove_namespace(&self.assets, namespace);

        self.element_packages
            .remove_namespace(&self.assets, namespace);

        self.status_packages
            .remove_namespace(&self.assets, namespace);

        self.tile_state_packages
            .remove_namespace(&self.assets, namespace);
    }

    pub fn resolve_package_download_path(
        &self,
        category: PackageCategory,
        id: &PackageId,
    ) -> String {
        if let Some(package) = self.package_info(category, PackageNamespace::Local, id) {
            package.base_path.clone()
        } else {
            let encoded_id = uri_encode(id.as_str());
            format!(
                "{}{}{}/",
                ResourcePaths::data_folder(),
                category.mod_path(),
                encoded_id
            )
        }
    }

    /// Returns None when the website is down
    pub fn request_latest_hashes<P: FnMut(usize, usize) + 'static>(
        &self,
        progress_callback: P,
    ) -> impl futures::Future<Output = Option<Vec<(PackageCategory, PackageId, FileHash)>>> + use<P>
    {
        let package_ids = self
            .packages(PackageNamespace::Local)
            .filter(|info| info.category != PackageCategory::Character)
            .map(|info| &info.id)
            .collect();

        let repo = &self.config.package_repo;
        request_package_hashes(repo, package_ids, progress_callback)
    }
}
