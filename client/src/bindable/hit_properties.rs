use crate::battle::{AttackContext, ElementRegistry};
use crate::bindable::*;
use crate::render::FrameTime;
use structures::collections::VecMap;

#[derive(Clone)]
pub struct HitProperties {
    pub damage: i32,
    pub flags: HitFlags,
    pub durations: VecMap<HitFlags, FrameTime>,
    pub element: usize,
    pub secondary_element: usize,
    pub drag: Drag, // only used if HitFlags::Drag is set
    pub context: AttackContext,
}

impl Default for HitProperties {
    fn default() -> Self {
        HitProperties {
            damage: 0,
            flags: HitFlag::NONE,
            durations: Default::default(),
            element: 0,
            secondary_element: 0,
            drag: Drag::default(),
            context: AttackContext::default(),
        }
    }
}

impl HitProperties {
    pub fn blank() -> Self {
        HitProperties {
            damage: 0,
            flags: 0,
            durations: Default::default(),
            element: 0,
            secondary_element: 0,
            drag: Drag::default(),
            context: AttackContext::default(),
        }
    }

    pub fn drags(&self) -> bool {
        self.drag.distance > 0
            && self.drag.direction != Direction::None
            && self.flags & HitFlag::DRAG != HitFlag::NONE
    }

    pub fn is_super_effective(
        &self,
        element_registry: &ElementRegistry,
        test_element: usize,
    ) -> bool {
        let weaknesses = element_registry.get_weaknesses(test_element);
        weaknesses.contains(&self.element) || weaknesses.contains(&self.secondary_element)
    }
}

impl<'lua> rollback_mlua::FromLua<'lua> for HitProperties {
    fn from_lua(
        lua_value: rollback_mlua::Value<'lua>,
        _lua: &'lua rollback_mlua::Lua,
    ) -> rollback_mlua::Result<Self> {
        let table = match lua_value {
            rollback_mlua::Value::Table(table) => table,
            _ => {
                return Err(rollback_mlua::Error::FromLuaConversionError {
                    from: lua_value.type_name(),
                    to: "HitProperties",
                    message: None,
                });
            }
        };

        Ok(HitProperties {
            damage: table.raw_get("damage").unwrap_or_default(),
            flags: table.get("flags").unwrap_or_default(),
            durations: VecMap::from_iter_no_dedup(
                table
                    .get::<_, rollback_mlua::Table>("status_durations")?
                    .pairs()
                    .flatten(),
            ),
            element: table.raw_get("element").unwrap_or_default(),
            secondary_element: table.raw_get("secondary_element").unwrap_or_default(),
            drag: table.raw_get("drag").unwrap_or_default(),
            context: table.raw_get("context").unwrap_or_default(),
        })
    }
}

impl<'lua> rollback_mlua::IntoLua<'lua> for HitProperties {
    fn into_lua(
        self,
        lua: &'lua rollback_mlua::Lua,
    ) -> rollback_mlua::Result<rollback_mlua::Value<'lua>> {
        (&self).into_lua(lua)
    }
}

impl<'lua> rollback_mlua::IntoLua<'lua> for &HitProperties {
    fn into_lua(
        self,
        lua: &'lua rollback_mlua::Lua,
    ) -> rollback_mlua::Result<rollback_mlua::Value<'lua>> {
        let table = lua.create_table()?;
        table.raw_set("damage", self.damage)?;
        table.raw_set("flags", self.flags)?;
        table.raw_set(
            "status_durations",
            lua.create_table_from(self.durations.iter().cloned())?,
        )?;
        table.raw_set("element", self.element)?;
        table.raw_set("secondary_element", self.secondary_element)?;
        table.raw_set("drag", self.drag)?;
        table.raw_set("context", &self.context)?;

        Ok(rollback_mlua::Value::Table(table))
    }
}
