use crate::ResourcePaths;
use crate::packages::{ElementName, PackageInfo, PackageNamespace};
use crate::resources::Globals;
use framework::prelude::GameIO;
use packets::structures::PackageCategory;
use std::collections::HashMap;
use std::sync::Arc;

pub struct ElementData {
    pub icon_path: String,
    pub weaknesses: Vec<usize>,
}

#[derive(Default)]
pub struct ElementRegistry {
    name_map: HashMap<ElementName, usize>,
    sensitive_map: HashMap<Arc<str>, usize>,
    list: Vec<ElementData>,
}

impl ElementRegistry {
    pub fn get_icon_path(&self, element: usize) -> &str {
        self.list
            .get(element)
            .map(|data| data.icon_path.as_str())
            .unwrap_or(ResourcePaths::UNKNOWN_ELEMENT)
    }

    pub fn get_weaknesses(&self, element: usize) -> &[usize] {
        self.list
            .get(element)
            .map(|data| data.weaknesses.as_slice())
            .unwrap_or(&[])
    }

    pub fn get_index(&self, name: &ElementName) -> Option<usize> {
        self.name_map.get(name).cloned()
    }

    pub fn get_index_for_str(&self, name: &str) -> Option<usize> {
        self.sensitive_map.get(name).cloned()
    }

    pub fn init(&mut self, game_io: &GameIO, dependencies: &[(&PackageInfo, PackageNamespace)]) {
        let globals = Globals::from_resources(game_io);
        let packages = &globals.element_packages;

        let base_index = self.list.len();
        let mut package_list = Vec::new();

        for (info, namespace) in dependencies {
            if info.category != PackageCategory::Element {
                continue;
            }

            let Some(package) = packages.package_or_fallback(*namespace, &info.id) else {
                continue;
            };

            let name_key = &package.element_name;

            if self.name_map.contains_key(name_key) {
                // already registered
                continue;
            }

            let i = base_index + package_list.len();
            package_list.push(package);

            self.name_map.insert(name_key.clone(), i);

            let sensitive_key = &package.element_sensitive_name;
            self.sensitive_map.insert(sensitive_key.clone(), i);
        }

        // build element data list now that we have a map from name to index
        for package in &package_list {
            self.list.push(ElementData {
                icon_path: package.icon_texture_path.clone(),
                weaknesses: package
                    .weaknesses
                    .iter()
                    .flat_map(|name| self.name_map.get(name))
                    .copied()
                    .collect(),
            });
        }

        // allow strengths to add to weaknesses
        for package in package_list {
            let Some(&i) = self.name_map.get(&package.element_name) else {
                continue;
            };

            for element_name in &package.strengths {
                let Some(&j) = self.name_map.get(element_name) else {
                    continue;
                };

                self.list[j].weaknesses.push(i);
            }
        }
    }
}
