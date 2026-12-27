use crate::bindable::{GenerationalIndex, SpriteColorMode};
use crate::packages::ElementName;
use crate::render::{SpriteColorQueue, SpriteNode, Tree};
use crate::resources::*;
use framework::prelude::*;

pub struct ElementSprite {
    position: Vec2,
    icon: Sprite,
}

impl ElementSprite {
    pub const SIZE: Vec2 = Vec2::splat(14.0);

    pub fn new(game_io: &GameIO, icon_path: &str) -> Self {
        let globals = Globals::from_resources(game_io);
        let assets = &globals.assets;

        Self {
            position: Vec2::ZERO,
            icon: assets.new_sprite(game_io, icon_path),
        }
    }

    pub fn new_from_local(game_io: &GameIO, element_name: &ElementName) -> Self {
        let globals = Globals::from_resources(game_io);
        let icon_path = globals
            .element_map
            .get_icon_path(&globals.element_packages, element_name);

        Self::new(game_io, icon_path)
    }

    pub fn insert_node(
        sprite_tree: &mut Tree<SpriteNode>,
        parent_index: GenerationalIndex,
        game_io: &GameIO,
        icon_path: &str,
    ) -> Option<GenerationalIndex> {
        let globals = Globals::from_resources(game_io);
        let assets = &globals.assets;

        let base_node = SpriteNode::new(game_io, SpriteColorMode::Multiply);
        let base_index = sprite_tree.insert_child(parent_index, base_node)?;

        let mut frame_node = SpriteNode::new(game_io, SpriteColorMode::Multiply);
        let texture = assets.texture(game_io, ResourcePaths::ELEMENT_FRAME);
        frame_node.set_texture_direct(texture);
        frame_node.set_offset(Self::resolve_centered_offset(frame_node.size()));
        sprite_tree.insert_child(base_index, frame_node);

        let mut icon_node = SpriteNode::new(game_io, SpriteColorMode::Multiply);
        let texture = assets.texture(game_io, icon_path);
        icon_node.set_texture_direct(texture);
        icon_node.set_offset(Self::resolve_centered_offset(icon_node.size()));
        icon_node.set_layer(-1);
        sprite_tree.insert_child(base_index, icon_node);

        Some(base_index)
    }

    pub fn position(&self) -> Vec2 {
        self.position
    }

    pub fn set_position(&mut self, position: Vec2) {
        self.position = position;
    }

    pub fn draw(&mut self, game_io: &GameIO, sprite_queue: &mut SpriteColorQueue) {
        let globals = Globals::from_resources(game_io);
        let assets = &globals.assets;

        let mut frame = assets.new_sprite(game_io, ResourcePaths::ELEMENT_FRAME);
        Self::position_sprite(self.position, &mut frame);
        sprite_queue.draw_sprite(&frame);

        Self::position_sprite(self.position, &mut self.icon);
        sprite_queue.draw_sprite(&self.icon);
    }

    pub fn into_sprites(mut self, game_io: &GameIO) -> impl Iterator<Item = Sprite> {
        let globals = Globals::from_resources(game_io);
        let assets = &globals.assets;

        let mut frame = assets.new_sprite(game_io, ResourcePaths::ELEMENT_FRAME);

        Self::position_sprite(self.position, &mut frame);
        Self::position_sprite(self.position, &mut self.icon);

        [frame, self.icon].into_iter()
    }

    fn position_sprite(position: Vec2, sprite: &mut Sprite) {
        sprite.set_position(position + Self::resolve_centered_offset(sprite.size()));
    }

    fn resolve_centered_offset(size: Vec2) -> Vec2 {
        (Self::SIZE - size) * 0.5
    }
}
