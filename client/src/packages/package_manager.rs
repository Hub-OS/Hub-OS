use super::{ChildPackageInfo, Package, PackageId, PackageInfo, PackageNamespace};
use crate::bindable::GenerationalIndex;
use crate::resources::{LocalAssetManager, ResourcePaths, StringInterner};
use crate::structures::SlotMap;
use packets::structures::FileHash;
use std::collections::{HashMap, HashSet};

pub use packets::structures::PackageCategory;

pub struct PackageManager<T> {
    package_category: PackageCategory,
    package_maps: HashMap<PackageNamespace, HashMap<PackageId, GenerationalIndex>>,
    packages: SlotMap<T>,
}

impl<T: Package> PackageManager<T> {
    pub fn new(package_category: PackageCategory) -> Self {
        Self {
            package_category,
            package_maps: HashMap::new(),
            packages: Default::default(),
        }
    }

    pub fn category(&self) -> PackageCategory {
        self.package_category
    }

    pub fn namespaces(&self) -> impl Iterator<Item = PackageNamespace> + '_ {
        self.package_maps.keys().cloned()
    }

    pub fn package_ids(&self, ns: PackageNamespace) -> impl Iterator<Item = &PackageId> + '_ {
        let mut visited = HashSet::new();

        self.package_maps
            .get(&ns)
            .into_iter()
            .flat_map(|packages| packages.values().copied())
            .filter(move |&key| visited.insert(key))
            .flat_map(|key| self.packages.get(key))
            .map(|package| &package.package_info().id)
    }

    pub fn packages(&self, ns: PackageNamespace) -> impl Iterator<Item = &T> {
        let mut visited = HashSet::new();

        self.package_maps
            .get(&ns)
            .into_iter()
            .flat_map(|packages| packages.values().copied())
            .filter(move |&key| visited.insert(key))
            .flat_map(|key| self.packages.get(key))
    }

    pub fn package(&self, ns: PackageNamespace, id: &PackageId) -> Option<&T> {
        let key = self.package_maps.get(&ns)?.get(id)?;
        self.packages.get(*key)
    }

    pub fn package_or_fallback(&self, ns: PackageNamespace, id: &PackageId) -> Option<&T> {
        ns.find_with_fallback(|ns| self.package(ns, id))
    }

    pub fn child_packages(&self, ns: PackageNamespace) -> Vec<ChildPackageInfo> {
        self.packages(ns)
            .flat_map(|package| {
                let package_info = package.package_info();

                package_info
                    .child_id_path_pairs
                    .iter()
                    .cloned()
                    .map(|(id, path)| ChildPackageInfo {
                        parent_id: package_info.id.clone(),
                        parent_type: self.package_category,
                        id,
                        path,
                    })
            })
            .collect()
    }

    // The callback can return false to cancel loading packages
    pub fn load_packages_in_folder<E>(
        &mut self,
        string_interner: &mut StringInterner,
        assets: &LocalAssetManager,
        namespace: PackageNamespace,
        path: &str,
        mut callback: impl FnMut(usize, usize) -> Result<(), E>,
    ) -> Result<(), E> {
        use std::fs;

        let _ = fs::create_dir_all(path);

        let paths: Vec<_> = fs::read_dir(path)
            .unwrap()
            .flatten()
            .filter_map(|entry| entry.path().to_str().map(|path| path.to_string()))
            .collect();

        let total = paths.len();

        for (i, base_path) in paths.into_iter().enumerate() {
            self.load_package(string_interner, assets, namespace, &base_path);
            callback(i, total)?;
        }

        Ok(())
    }

    pub fn load_child_packages<I>(
        &mut self,
        string_interner: &mut StringInterner,
        namespace: PackageNamespace,
        child_packages: I,
    ) where
        I: std::iter::IntoIterator<Item = ChildPackageInfo>,
    {
        for child_package_info in child_packages.into_iter() {
            self.load_child_package(string_interner, namespace, &child_package_info);
        }
    }

    pub fn load_child_package(
        &mut self,
        string_interner: &mut StringInterner,
        namespace: PackageNamespace,
        child_package_info: &ChildPackageInfo,
    ) -> bool {
        let Some(mut package_info) =
            self.generate_package_info(namespace, &child_package_info.path)
        else {
            return false;
        };

        let parent_tuple = (
            child_package_info.parent_type,
            child_package_info.parent_id.clone(),
        );

        package_info.id = child_package_info.id.clone();
        package_info.parent_package = Some(parent_tuple.clone());
        package_info.requirements.push(parent_tuple);

        self.internal_load_package(string_interner, package_info, toml::Table::new())
            .is_some()
    }

    pub fn load_package(
        &mut self,
        string_interner: &mut StringInterner,
        assets: &LocalAssetManager,
        namespace: PackageNamespace,
        path_str: &str,
    ) -> Option<&PackageInfo> {
        let path_string = ResourcePaths::clean(path_str);

        let mut package_info = self.generate_package_info(namespace, &path_string)?;

        // parse toml before zipping to resolve child packages
        // and provide enough details for correct output from `package_info.local_only()`
        let package_table = package_info.parse_toml(assets)?;

        let package_id =
            self.internal_load_package(string_interner, package_info, package_table)?;

        let package_map = self.package_maps.get_mut(&namespace)?;
        let key = package_map.get(&package_id)?;
        let package = self.packages.get_mut(*key)?;

        let Some(hash) = Self::zip_and_hash(package.package_info()) else {
            // remove this packages since it may cause desyncs
            // if it didn't need a hash we would've received Some(FileHash::ZERO)
            package_map.remove(&package_id)?;
            return None;
        };

        package.update_hash(hash);

        self.package(namespace, &package_id)
            .map(|package| package.package_info())
    }

    pub fn load_virtual_package(
        &mut self,
        string_interner: &mut StringInterner,
        assets: &LocalAssetManager,
        namespace: PackageNamespace,
        hash: FileHash,
    ) -> Option<&PackageInfo> {
        let Some(zip_meta) = assets.virtual_zip_meta(&hash) else {
            log::error!("Package {hash} has not been loaded as a virtual zip");
            return None;
        };

        let mut package_info = self.generate_package_info(namespace, &zip_meta.virtual_prefix)?;
        package_info.hash = hash;

        let package_table = package_info.parse_toml(assets)?;
        let package_id =
            self.internal_load_package(string_interner, package_info, package_table)?;

        // increment usage after we're certain it's in use
        assets.add_virtual_zip_use(&hash);

        self.package(namespace, &package_id)
            .map(|package| package.package_info())
    }

    fn generate_package_info(
        &self,
        namespace: PackageNamespace,
        path: &str,
    ) -> Option<PackageInfo> {
        let Some((base_path, script_path)) = Self::resolve_package_paths(path) else {
            log::error!(
                "Failed to resolve parent folder for {:?}?",
                ResourcePaths::shorten(path)
            );
            return None;
        };

        Some(PackageInfo {
            id: PackageId::new_blank(),
            past_ids: Default::default(),
            hash: FileHash::ZERO,
            tags: Default::default(),
            shareable: true,
            category: self.package_category,
            namespace,
            base_path: base_path.clone(),
            script_path,
            toml_path: base_path + "package.toml",
            parent_package: None,
            child_id_path_pairs: Vec::new(),
            requirements: Vec::new(),
        })
    }

    fn resolve_package_paths(path: &str) -> Option<(String, String)> {
        let base_path;
        let script_path;

        let path = if ResourcePaths::is_absolute(path) {
            path.to_string()
        } else {
            ResourcePaths::data_folder_absolute(path)
        };

        if path.to_lowercase().ends_with(".lua") {
            // assume file
            // not actually checking since we deal with virtual files
            let path = ResourcePaths::clean(&path);
            let file_parent_path = ResourcePaths::parent(&path)?.to_string();

            base_path = file_parent_path;
            script_path = path;
        } else {
            base_path = ResourcePaths::clean_folder(&path);
            script_path = base_path.clone() + "entry.lua";
        }

        Some((base_path, script_path))
    }

    fn zip_and_hash(package_info: &PackageInfo) -> Option<FileHash> {
        if package_info.parent_package.is_some() {
            log::error!(
                "{:?}: Child packages should not be calling PackageManager::zip_and_hash",
                package_info.base_path
            );
            return None;
        }

        if !package_info.shareable {
            // file can't be downloaded or shared by client, no need to resolve hash
            return Some(FileHash::ZERO);
        }

        let data = match packets::zip::compress(&package_info.base_path) {
            Ok(data) => data,
            Err(e) => {
                log::error!("Failed to zip package {:?}: {e}", package_info.base_path);
                return None;
            }
        };

        let hash = FileHash::hash(&data);

        if package_info.local_only() {
            // file won't be sent, no need to save a zipped copy
            return Some(hash);
        }

        let mod_cache_folder = ResourcePaths::mod_cache_folder();
        let path = format!("{mod_cache_folder}{hash}.zip");

        if std::path::Path::new(&path).exists() {
            // file already cached
            return Some(hash);
        }

        if let Err(e) = std::fs::create_dir_all(&mod_cache_folder) {
            log::error!("Failed to create cache folder {mod_cache_folder:?}: {e}",);
        }

        if let Err(e) = std::fs::write(&path, data) {
            log::error!("Failed to cache package zip {path:?}: {e}");
            return None;
        }

        Some(hash)
    }

    fn internal_load_package(
        &mut self,
        string_interner: &mut StringInterner,
        package_info: PackageInfo,
        package_table: toml::Table,
    ) -> Option<PackageId> {
        let package = T::load_new(string_interner, package_info, package_table);

        let package_info = package.package_info();
        let package_id = package_info.id.clone();

        if package_id.is_blank() {
            log::error!(
                "Package is missing a package_id {:?}",
                ResourcePaths::shorten(&package_info.script_path)
            );
            return None;
        }

        let package_map = self.package_maps.entry(package_info.namespace).or_default();

        for id in std::iter::once(&package_id).chain(&package_info.past_ids) {
            if package_map.contains_key(id) {
                log::error!("Duplicate package_id {id:?}");
                return None;
            }
        }

        let package_id_ref = &package_id;
        self.packages.insert_with_key(move |key| {
            let package_info = package.package_info();

            for id in std::iter::once(package_id_ref).chain(&package_info.past_ids) {
                package_map.insert(id.clone(), key);
            }

            package
        });

        Some(package_id)
    }

    pub fn unload_package(
        &mut self,
        assets: &LocalAssetManager,
        namespace: PackageNamespace,
        id: &PackageId,
    ) {
        let Some(package_map) = self.package_maps.get_mut(&namespace) else {
            return;
        };

        let Some(key) = package_map.remove(id) else {
            return;
        };

        let Some(package) = self.packages.remove(key) else {
            return;
        };

        for id in &package.package_info().past_ids {
            package_map.remove(id);
        }

        let package_info = package.package_info();

        if package_info.is_virtual() && package_info.hash != FileHash::ZERO {
            assets.remove_virtual_zip_use(&package_info.hash);
        }
    }

    pub fn remove_namespace(&mut self, assets: &LocalAssetManager, namespace: PackageNamespace) {
        let Some(packages) = self.package_maps.remove(&namespace) else {
            return;
        };

        for (_, key) in packages {
            let Some(package) = self.packages.remove(key) else {
                continue;
            };

            let package_info = package.package_info();

            if package_info.is_virtual() && package_info.hash != FileHash::ZERO {
                assets.remove_virtual_zip_use(&package_info.hash);
            }
        }
    }
}
