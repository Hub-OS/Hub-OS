use framework::prelude::Rect;

pub struct LuaRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl From<Rect> for LuaRect {
    fn from(v: Rect) -> Self {
        Self {
            x: v.x,
            y: v.y,
            w: v.width,
            h: v.height,
        }
    }
}

impl<'lua> rollback_mlua::FromLua<'lua> for LuaRect {
    fn from_lua(
        lua_value: rollback_mlua::Value<'lua>,
        _lua: &'lua rollback_mlua::Lua,
    ) -> rollback_mlua::Result<Self> {
        let table = match lua_value {
            rollback_mlua::Value::Table(table) => table,
            _ => {
                return Err(rollback_mlua::Error::FromLuaConversionError {
                    from: lua_value.type_name(),
                    to: "LuaRect",
                    message: None,
                });
            }
        };

        Ok(LuaRect {
            x: table.get("x").unwrap_or_default(),
            y: table.get("y").unwrap_or_default(),
            w: table.get("w").unwrap_or_default(),
            h: table.get("h").unwrap_or_default(),
        })
    }
}

impl<'lua> rollback_mlua::IntoLua<'lua> for LuaRect {
    fn into_lua(
        self,
        lua: &'lua rollback_mlua::Lua,
    ) -> rollback_mlua::Result<rollback_mlua::Value<'lua>> {
        let table = lua.create_table()?;

        table.set("x", self.x)?;
        table.set("y", self.y)?;
        table.set("w", self.w)?;
        table.set("h", self.h)?;

        Ok(rollback_mlua::Value::Table(table))
    }
}
