use super::{BattleLuaApi, ENTITY_TABLE, GAME_FOLDER_REGISTRY_KEY, RESOURCES_TABLE};
use crate::battle::{BattleCallback, Player};
use crate::bindable::{AudioBehavior, EntityId, InputQuery, LuaColor};
use crate::lua_api::LISTENERS_REGISTRY_KEY;
use crate::lua_api::battle_api::errors::invalid_memory_value;
use crate::lua_api::helpers::absolute_path;
use crate::resources::{AssetManager, Globals};
use crate::transitions::flash_color;
use packets::structures::MemoryCell;

pub fn inject_engine_api(lua_api: &mut BattleLuaApi) {
    lua_api.add_dynamic_function(RESOURCES_TABLE, "load_texture", |api_ctx, lua, params| {
        let path = absolute_path(lua, lua.unpack_multi(params)?)?;

        // cache the texture
        let api_ctx = api_ctx.borrow();
        let game_io = api_ctx.game_io;
        let globals = Globals::from_resources(game_io);
        globals.assets.texture(game_io, &path);

        // pass the string right back since passing pointers is not safe
        lua.pack_multi(path)
    });

    lua_api.add_dynamic_function(RESOURCES_TABLE, "load_audio", |api_ctx, lua, params| {
        let path = absolute_path(lua, lua.unpack_multi(params)?)?;

        // cache the sound
        let api_ctx = api_ctx.borrow();
        let game_io = &api_ctx.game_io;
        let globals = Globals::from_resources(game_io);
        globals.assets.audio(game_io, &path);

        lua.pack_multi(path)
    });

    lua_api.add_dynamic_function(RESOURCES_TABLE, "play_audio", |api_ctx, lua, params| {
        let (path, behavior): (String, Option<AudioBehavior>) = lua.unpack_multi(params)?;
        let path = absolute_path(lua, path)?;
        let behavior = behavior.unwrap_or_default();

        let api_ctx = api_ctx.borrow();
        let game_io = &api_ctx.game_io;
        let simulation = &api_ctx.simulation;
        let resources = &api_ctx.resources;

        let globals = Globals::from_resources(game_io);
        let sound_buffer = globals.assets.audio(game_io, &path);
        simulation.play_sound_with_behavior(game_io, resources, &sound_buffer, behavior);

        lua.pack_multi(())
    });

    lua_api.add_dynamic_function(ENTITY_TABLE, "play_audio", |api_ctx, lua, params| {
        let (player_table, path, behavior): (rollback_mlua::Table, String, Option<AudioBehavior>) =
            lua.unpack_multi(params)?;
        let path = absolute_path(lua, path)?;
        let behavior = behavior.unwrap_or_default();

        let api_ctx = &mut *api_ctx.borrow_mut();
        let game_io = api_ctx.game_io;
        let resources = api_ctx.resources;
        let simulation = &mut api_ctx.simulation;
        let entities = &mut simulation.entities;

        let entity_id: EntityId = player_table.raw_get("#id")?;

        let player = entities.query_one_mut::<&Player>(entity_id.into()).ok();

        if player.is_some_and(|player| player.index == simulation.local_player_index) {
            let globals = Globals::from_resources(game_io);
            let sound_buffer = globals.assets.audio(game_io, &path);

            simulation.play_sound_with_behavior(game_io, resources, &sound_buffer, behavior);
        }

        lua.pack_multi(())
    });

    lua_api.add_dynamic_function(RESOURCES_TABLE, "stop_music", |api_ctx, lua, _| {
        let api_ctx = api_ctx.borrow();
        let game_io = api_ctx.game_io;
        let resources = &api_ctx.resources;
        let simulation = &api_ctx.simulation;

        simulation.stop_music(game_io, resources);

        lua.pack_multi(())
    });

    lua_api.add_dynamic_function(RESOURCES_TABLE, "play_music", |api_ctx, lua, params| {
        let (path, loops): (String, Option<bool>) = lua.unpack_multi(params)?;

        let path = absolute_path(lua, path)?;
        let loops = loops.unwrap_or(true);

        let api_ctx = api_ctx.borrow();
        let game_io = api_ctx.game_io;
        let resources = &api_ctx.resources;
        let simulation = &api_ctx.simulation;

        let globals = Globals::from_resources(game_io);
        let sound_buffer = globals.assets.audio(game_io, &path);
        simulation.play_music(game_io, resources, &sound_buffer, loops);

        lua.pack_multi(())
    });

    lua_api.add_dynamic_function(RESOURCES_TABLE, "game_folder", |_, lua, _| {
        let path_str: rollback_mlua::String = lua.named_registry_value(GAME_FOLDER_REGISTRY_KEY)?;
        lua.pack_multi(path_str)
    });

    lua_api.add_dynamic_function(RESOURCES_TABLE, "white_flash_color", |api_ctx, lua, _| {
        let game_io = api_ctx.borrow().game_io;
        let color = flash_color(game_io);
        lua.pack_multi(LuaColor::from(color))
    });

    lua_api.add_dynamic_function(RESOURCES_TABLE, "is_local", |api_ctx, lua, params| {
        let index: usize = lua.unpack_multi(params)?;

        let api_ctx = api_ctx.borrow_mut();
        lua.pack_multi(api_ctx.simulation.local_player_index == index)
    });

    lua_api.add_dynamic_function(RESOURCES_TABLE, "local_index", |api_ctx, lua, _| {
        let api_ctx = api_ctx.borrow();
        lua.pack_multi(api_ctx.simulation.local_player_index)
    });

    lua_api.add_dynamic_function(RESOURCES_TABLE, "is_connected", |api_ctx, lua, params| {
        let index: usize = lua.unpack_multi(params)?;

        let api_ctx = api_ctx.borrow();
        let inputs = &api_ctx.simulation.inputs;
        let connected = inputs
            .get(index)
            .map(|input| !input.disconnected())
            .unwrap_or_default();

        lua.pack_multi(connected)
    });

    lua_api.add_dynamic_function(
        RESOURCES_TABLE,
        "is_input_connected",
        |api_ctx, lua, params| {
            let index: usize = lua.unpack_multi(params)?;

            let api_ctx = api_ctx.borrow();
            let inputs = &api_ctx.simulation.inputs;
            let input_connected = inputs
                .get(index)
                .map(|input| !input.input_disconnected())
                .unwrap_or_default();

            lua.pack_multi(input_connected)
        },
    );

    lua_api.add_dynamic_function(RESOURCES_TABLE, "input_has", |api_ctx, lua, params| {
        let (index, input_query): (usize, InputQuery) = lua.unpack_multi(params)?;

        let mut api_ctx = api_ctx.borrow_mut();
        let simulation = &mut api_ctx.simulation;

        let Some(player_input) = &simulation.inputs.get(index) else {
            return lua.pack_multi(false);
        };

        let result = match input_query {
            InputQuery::JustPressed(input) => player_input.was_just_pressed(input),
            InputQuery::Pulsed(input) => player_input.pulsed(input),
            InputQuery::Held(input) => player_input.is_down(input),
        };

        lua.pack_multi(result)
    });

    lua_api.add_dynamic_function(RESOURCES_TABLE, "namespace", |api_ctx, lua, _| {
        let api_ctx = api_ctx.borrow();

        let vms = api_ctx.resources.vm_manager.vms();
        let vm = &vms[api_ctx.vm_index];
        let namespace = vm.preferred_namespace();

        lua.pack_multi(namespace)
    });

    lua_api.add_dynamic_function(RESOURCES_TABLE, "get", |api_ctx, lua, params| {
        let key: rollback_mlua::String = lua.unpack_multi(params)?;

        let api_ctx = api_ctx.borrow();

        let key = key.as_bytes();
        let Some(value) = api_ctx.simulation.shared_data.get(key) else {
            return lua.pack_multi(());
        };

        match value {
            MemoryCell::Boolean(v) => lua.pack_multi(*v),
            MemoryCell::Integer(v) => lua.pack_multi(*v),
            MemoryCell::Float(v) => lua.pack_multi(*v),
            MemoryCell::String(v) => lua.pack_multi(lua.create_string(v)?),
        }
    });

    lua_api.add_dynamic_function(RESOURCES_TABLE, "set", |api_ctx, lua, params| {
        let (key, value): (rollback_mlua::String, rollback_mlua::Value) =
            lua.unpack_multi(params)?;

        let key = key.as_bytes();

        let mut api_ctx = api_ctx.borrow_mut();

        let v = match value {
            rollback_mlua::Value::Boolean(v) => v.into(),
            rollback_mlua::Value::Integer(v) => v.into(),
            rollback_mlua::Value::Number(v) => v.into(),
            rollback_mlua::Value::String(v) => MemoryCell::String(v.as_bytes().into()),
            rollback_mlua::Value::Nil => {
                api_ctx.simulation.shared_data.remove(key);

                return lua.pack_multi(());
            }
            _ => return Err(invalid_memory_value()),
        };

        api_ctx.simulation.shared_data.insert(key.into(), v);

        lua.pack_multi(())
    });

    lua_api.add_dynamic_function(RESOURCES_TABLE, "listen", |api_ctx, lua, params| {
        let (event, function): (rollback_mlua::String, rollback_mlua::Function) =
            lua.unpack_multi(params)?;

        let mut api_ctx = api_ctx.borrow_mut();
        let vm_index = api_ctx.vm_index;
        let simulation = &mut *api_ctx.simulation;

        // store callback in engine
        let key = event.as_bytes();
        let callback = BattleCallback::new_lua_callback(lua, vm_index, function.clone())?;

        let listeners = simulation.listeners.entry(key.into()).or_default();

        let remove_key = listeners.insert(callback);

        // ensure the listeners table exists so we can store the remove key
        let table = if let Ok(table) =
            lua.named_registry_value::<rollback_mlua::Table>(LISTENERS_REGISTRY_KEY)
        {
            table
        } else {
            let table = lua.create_table()?;
            lua.set_named_registry_value(LISTENERS_REGISTRY_KEY, table.clone())?;
            table
        };

        // store the remove key so we can unset this later
        table.set(function, remove_key)?;

        lua.pack_multi(())
    });

    lua_api.add_dynamic_function(
        RESOURCES_TABLE,
        "remove_listener",
        |api_ctx, lua, params| {
            let (event, function): (rollback_mlua::String, rollback_mlua::Function) =
                lua.unpack_multi(params)?;

            // get the remove key
            let table: rollback_mlua::Table = lua.named_registry_value(LISTENERS_REGISTRY_KEY)?;
            let remove_key = table.raw_get(function.clone())?;

            // get listeners for this event
            let mut api_ctx = api_ctx.borrow_mut();
            let simulation = &mut *api_ctx.simulation;

            let key = event.as_bytes();
            let Some(listeners) = simulation.listeners.get_mut(key) else {
                return lua.pack_multi(());
            };

            // remove listener
            listeners.remove(remove_key);

            // remove from table to free memory
            table.raw_remove(function)?;

            lua.pack_multi(())
        },
    );

    lua_api.add_dynamic_function(RESOURCES_TABLE, "notify", |api_ctx, lua, params| {
        let event: rollback_mlua::String = lua.unpack_multi(params)?;

        let mut api_ctx = api_ctx.borrow_mut();
        let game_io = api_ctx.game_io;
        let resources = api_ctx.resources;
        let simulation = &mut *api_ctx.simulation;

        let key = event.as_bytes();
        let Some(listeners) = simulation.listeners.get(key) else {
            return lua.pack_multi(());
        };

        simulation
            .pending_callbacks
            .extend(listeners.values().cloned());

        simulation.call_pending_callbacks(game_io, resources);

        lua.pack_multi(())
    });
}
