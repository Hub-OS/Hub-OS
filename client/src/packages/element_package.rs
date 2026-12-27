use super::*;
use crate::ResourcePaths;
use crate::render::ui::{PackageListing, PackagePreviewData};
use crate::resources::StringInterner;
use packets::structures::FileHash;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct ElementName {
    string: Arc<str>,
}

impl ElementName {
    const NONE_STR: &str = "none";

    pub fn is_none(&self) -> bool {
        &*self.string == Self::NONE_STR
    }

    pub fn new_non_interned(s: &str) -> Self {
        if s.is_empty() {
            Self::new_non_interned(Self::NONE_STR)
        } else {
            Self {
                string: s.to_lowercase().into(),
            }
        }
    }

    pub fn new_non_interned_none() -> Self {
        Self::new_non_interned(Self::NONE_STR)
    }

    pub fn intern(string_interner: &mut StringInterner, s: &str) -> Self {
        if s.is_empty() {
            return Self {
                string: string_interner.intern(Self::NONE_STR),
            };
        }

        Self {
            string: string_interner.intern(s.to_lowercase().as_str()),
        }
    }

    pub fn as_lowercase_str(&self) -> &str {
        &self.string
    }
}

impl Default for ElementName {
    fn default() -> Self {
        Self::new_non_interned_none()
    }
}

#[derive(Default)]
pub struct ElementMap {
    element_packages: HashMap<ElementName, PackageId>,
    element_order: HashMap<ElementName, usize>,
}

impl ElementMap {
    pub fn get_order(&self, element_name: &ElementName) -> usize {
        self.element_order
            .get(element_name)
            .cloned()
            .unwrap_or(self.element_order.len())
    }

    pub fn total_elements(&self) -> usize {
        self.element_order.len()
    }

    pub fn get_package_id(&self, element_name: &ElementName) -> Option<&PackageId> {
        self.element_packages.get(element_name)
    }

    pub fn get_local_package<'a>(
        &self,
        element_packages: &'a PackageManager<ElementPackage>,
        element: &ElementName,
    ) -> Option<&'a ElementPackage> {
        self.get_package_id(element)
            .and_then(|id| element_packages.package_or_fallback(PackageNamespace::Local, id))
    }

    pub fn element_packages_sorted<'a>(
        &self,
        element_packages: &'a PackageManager<ElementPackage>,
    ) -> Vec<&'a ElementPackage> {
        let mut packages: Vec<_> = self
            .element_packages
            .values()
            .flat_map(|id| element_packages.package_or_fallback(PackageNamespace::Local, id))
            .collect();

        packages.sort_by_cached_key(|package| {
            (
                package.package_info.namespace,
                package.package_info.id.clone(),
            )
        });

        packages
    }

    pub fn get_icon_path<'a>(
        &self,
        element_packages: &'a PackageManager<ElementPackage>,
        element: &ElementName,
    ) -> &'a str {
        self.get_package_id(element)
            .and_then(|id| element_packages.package_or_fallback(PackageNamespace::Local, id))
            .map(|package| package.icon_texture_path.as_str())
            .unwrap_or(ResourcePaths::UNKNOWN_ELEMENT)
    }

    pub fn rebuild(&mut self, element_packages: &PackageManager<ElementPackage>) {
        let package_iter = [PackageNamespace::BuiltIn, PackageNamespace::Local]
            .into_iter()
            .flat_map(|ns| element_packages.packages(ns));

        self.element_packages.clear();
        self.element_order.clear();

        for package in package_iter {
            let previous_value = self.element_packages.insert(
                package.element_name.clone(),
                package.package_info.id.clone(),
            );

            if previous_value.is_none() {
                let key = package.element_name.clone();
                self.element_order.insert(key, self.element_order.len());
            }
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ElementMeta {
    category: String,
    name: String,
    long_name: String,
    description: String,
    icon_texture_path: String,
    preview_texture_path: String,
    element_name: String,
    strengths: Vec<String>,
    weaknesses: Vec<String>,
}

#[derive(Default, Clone)]
pub struct ElementPackage {
    pub package_info: PackageInfo,
    pub name: Arc<str>,
    pub long_name: Arc<str>,
    pub description: Arc<str>,
    pub icon_texture_path: String,
    pub preview_texture_path: String,
    pub element_name: ElementName,
    pub element_sensitive_name: Arc<str>,
    pub strengths: Vec<ElementName>,
    pub weaknesses: Vec<ElementName>,
}

impl Package for ElementPackage {
    fn package_info(&self) -> &PackageInfo {
        &self.package_info
    }

    fn update_hash(&mut self, hash: FileHash) {
        self.package_info.hash = hash;
    }

    fn create_package_listing(&self) -> PackageListing {
        PackageListing {
            local: true,
            id: self.package_info.id.clone(),
            past_ids: self.package_info.past_ids.clone(),
            name: self.name.clone(),
            long_name: self.long_name.clone(),
            description: self.description.clone(),
            creator: Default::default(),
            contains_ai_generated_code: false,
            hash: self.package_info.hash,
            preview_data: PackagePreviewData::Element,
            dependencies: self.package_info.requirements.clone(),
        }
    }

    fn load_new(
        string_interner: &mut StringInterner,
        package_info: PackageInfo,
        package_table: toml::Table,
    ) -> Self {
        let mut package = Self {
            package_info,
            name: Default::default(),
            long_name: Default::default(),
            description: Default::default(),
            icon_texture_path: Default::default(),
            preview_texture_path: Default::default(),
            element_sensitive_name: Default::default(),
            element_name: Default::default(),
            strengths: Default::default(),
            weaknesses: Default::default(),
        };

        let meta: ElementMeta = match package_table.try_into() {
            Ok(toml) => toml,
            Err(e) => {
                log::error!("Failed to parse {:?}:\n{e}", package.package_info.toml_path);
                return package;
            }
        };

        if meta.category != "element" {
            log::error!(
                "Missing `category = \"element\"` in {:?}",
                package.package_info.toml_path
            );
        }

        let base_path = &package.package_info.base_path;

        package.name = meta.name.into();
        package.long_name = if meta.long_name.is_empty() {
            package.name.clone()
        } else {
            meta.long_name.into()
        };
        package.description = meta.description.into();
        package.icon_texture_path = base_path.clone() + &meta.icon_texture_path;
        package.preview_texture_path = base_path.clone() + &meta.preview_texture_path;
        package.element_name = ElementName::intern(string_interner, &meta.element_name);
        package.element_sensitive_name = meta.element_name.into();
        package.strengths = meta
            .strengths
            .into_iter()
            .map(|s| ElementName::intern(string_interner, &s))
            .collect();
        package.weaknesses = meta
            .weaknesses
            .into_iter()
            .map(|s| ElementName::intern(string_interner, &s))
            .collect();

        package
    }
}
