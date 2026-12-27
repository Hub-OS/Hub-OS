use crate::battle::AttackContext;
use crate::bindable::{CardProperties, Drag, HitFlags, HitProperties};
use crate::lua_api::{BattleLuaApi, ELEMENT_HELPER_TABLE, ELEMENT_TABLE, HIT_PROPS_TABLE};

pub fn inject_hit_props_api(lua_api: &mut BattleLuaApi) {
    // hit flags are in status_api.rs
    inject_elements_api(lua_api);

    // hit props
    lua_api.add_dynamic_function(HIT_PROPS_TABLE, "new", |_, lua, params| {
        let (damage, flags, element, mut rest): (i32, HitFlags, usize, rollback_mlua::MultiValue) =
            lua.unpack_multi(params)?;

        let middle_param = rest.pop_front().unwrap_or(rollback_mlua::Value::Nil);

        let secondary_element: usize;
        let context: Option<AttackContext>;

        match lua.unpack(middle_param.clone()) {
            Ok(element) => {
                secondary_element = element;
                context = if let Some(context_value) = rest.pop_front() {
                    lua.unpack::<Option<AttackContext>>(context_value)?
                } else {
                    None
                }
            }
            Err(_) => {
                secondary_element = 0;
                context = lua.unpack(middle_param)?;
            }
        };

        let drag = lua.unpack_multi::<Option<Drag>>(rest)?.unwrap_or_default();

        lua.pack_multi(HitProperties {
            damage,
            flags,
            durations: Default::default(),
            element,
            secondary_element,
            drag,
            context: context.unwrap_or_default(),
        })
    });

    lua_api.add_dynamic_function(HIT_PROPS_TABLE, "from_card", |_, lua, params| {
        let (card_properties, context, drag): (
            CardProperties,
            Option<AttackContext>,
            Option<Drag>,
        ) = lua.unpack_multi(params)?;

        lua.pack_multi(HitProperties {
            damage: card_properties.damage,
            flags: card_properties.hit_flags,
            durations: card_properties.status_durations,
            element: card_properties.element,
            secondary_element: card_properties.secondary_element,
            drag: drag.unwrap_or_default(),
            context: context.unwrap_or_default(),
        })
    });
}

pub fn inject_elements_api(lua_api: &mut BattleLuaApi) {
    lua_api.add_static_injector(|lua| {
        let globals = lua.globals();

        let meta_table = lua.create_table()?;
        meta_table.set(
            "__index",
            lua.create_function(
                |lua, (table, key): (rollback_mlua::Table, rollback_mlua::String)| {
                    let stored_value: Option<rollback_mlua::Value> = table.raw_get(key.clone())?;

                    if let Some(value) = stored_value {
                        return Ok(value);
                    }

                    let helper_table: rollback_mlua::Table =
                        lua.globals().raw_get(ELEMENT_HELPER_TABLE)?;

                    if let Ok(func) = helper_table.get::<_, rollback_mlua::Function>(key.clone()) {
                        // method
                        table.raw_set(key, func.clone())?;

                        Ok(rollback_mlua::Value::Function(func))
                    } else {
                        // hit flag
                        let resolve_flag: rollback_mlua::Function =
                            helper_table.get("resolve_element")?;

                        let value: rollback_mlua::Value = resolve_flag.call(key.clone())?;

                        table.raw_set(key, value.clone())?;

                        Ok(value)
                    }
                },
            )?,
        )?;

        let element_table = lua.create_table()?;
        element_table.set_metatable(Some(meta_table));
        globals.set(ELEMENT_TABLE, element_table)?;

        Ok(())
    });

    lua_api.add_dynamic_function(
        ELEMENT_HELPER_TABLE,
        "resolve_element",
        |api_ctx, lua, params| {
            let key: rollback_mlua::String = lua.unpack_multi(params)?;

            let api_ctx = api_ctx.borrow();
            let element_registry = &api_ctx.resources.element_registry;
            let element = element_registry.get_index_for_str(key.to_str()?);

            lua.pack_multi(element)
        },
    );

    lua_api.add_dynamic_function(
        ELEMENT_HELPER_TABLE,
        "is_weak_to",
        |api_ctx, lua, params| {
            let (a, b): (usize, usize) = lua.unpack_multi(params)?;

            let api_ctx = api_ctx.borrow();
            let weaknesses = api_ctx.resources.element_registry.get_weaknesses(a);

            lua.pack_multi(weaknesses.contains(&b))
        },
    );
}
