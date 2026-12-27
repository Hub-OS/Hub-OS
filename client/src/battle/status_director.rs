use super::{BattleCallback, Entity, StatusRegistry};
use crate::battle::{Living, Movement};
use crate::bindable::{Drag, EntityId, HitFlag, HitFlags};
use crate::render::FrameTime;
use crate::resources::DRAG_LOCKOUT;
use packets::structures::Direction;
use structures::collections::VecMap;

#[derive(Clone)]
struct AppliedStatus {
    status_flag: HitFlags,
    remaining_time: FrameTime,
    lifetime: FrameTime,
    destructor: Option<BattleCallback>,
    reapplied: bool,
}

#[derive(Clone, Default)]
pub struct StatusDirector {
    immunity: HitFlags,
    statuses: Vec<AppliedStatus>,
    new_statuses: Vec<AppliedStatus>,
    ready_destructors: Vec<BattleCallback>,
    drag: Option<Drag>,
    remaining_drag_lockout: u8,
    remaining_shake: u8,
}

impl StatusDirector {
    pub fn clear_statuses(&mut self, status_flags: HitFlags) {
        self.ready_destructors.extend(
            self.statuses
                .iter_mut()
                .filter(|s| status_flags & s.status_flag != 0)
                .flat_map(|status| status.destructor.take()),
        );

        self.statuses.retain(|s| status_flags & s.status_flag == 0);
        self.new_statuses
            .retain(|s| status_flags & s.status_flag == 0);
        self.drag = None;
        self.remaining_drag_lockout = 0;
    }

    pub fn applied(&self) -> impl Iterator<Item = (HitFlags, FrameTime)> {
        self.statuses
            .iter()
            .map(|status| (status.status_flag, status.remaining_time))
    }

    pub fn pending(&self) -> impl Iterator<Item = (HitFlags, FrameTime)> {
        self.new_statuses
            .iter()
            .map(|status| (status.status_flag, status.remaining_time))
    }

    pub fn clear_immunity(&mut self) {
        self.immunity = HitFlag::NONE;
    }

    pub fn add_immunity(&mut self, hit_flags: HitFlags) {
        self.immunity |= hit_flags;

        self.remove_statuses(hit_flags);
    }

    pub fn immunities(&self) -> HitFlags {
        self.immunity
    }

    pub fn set_destructor(&mut self, flag: HitFlags, destructor: Option<BattleCallback>) {
        let Some(status) = self
            .statuses
            .iter_mut()
            .find(|status| status.status_flag == flag)
        else {
            return;
        };

        status.destructor = destructor;
    }

    pub fn apply_hit_flags(
        &mut self,
        status_registry: &StatusRegistry,
        mut hit_flags: HitFlags,
        durations: &VecMap<HitFlags, FrameTime>,
    ) {
        hit_flags &= !self.immunity;

        // handle blocked_by / blocks_flags
        for registered_status in status_registry.registered_list() {
            if hit_flags & registered_status.flag == HitFlag::NONE {
                continue;
            }

            if hit_flags & status_registry.overrides_for(registered_status.flag) != HitFlag::NONE {
                hit_flags &= !registered_status.flag;
            }
        }

        for hit_flag in HitFlag::BAKED {
            if hit_flags & hit_flag == HitFlag::NONE {
                continue;
            }

            self.apply_status(hit_flag, 1);
        }

        for registered_status in status_registry.registered_list() {
            if hit_flags & registered_status.flag == HitFlag::NONE {
                continue;
            }

            let duration = durations
                .get(&registered_status.flag)
                .cloned()
                .unwrap_or_else(|| registered_status.duration_for(1));

            self.apply_status(registered_status.flag, duration);
        }
    }

    pub fn apply_status(&mut self, status_flag: HitFlags, duration: FrameTime) {
        self.apply_status_internal(AppliedStatus {
            status_flag,
            remaining_time: duration,
            lifetime: 0,
            destructor: None,
            reapplied: false,
        });
    }

    pub fn reapply_status(&mut self, status_flag: HitFlags, duration: FrameTime) {
        self.apply_status_internal(AppliedStatus {
            status_flag,
            remaining_time: duration,
            lifetime: 0,
            destructor: None,
            reapplied: true,
        });
    }

    fn apply_status_internal(&mut self, new_status: AppliedStatus) {
        if new_status.status_flag & self.immunity != 0 || new_status.remaining_time <= 0 {
            return;
        }

        self.new_statuses
            .retain(|status| status.status_flag != new_status.status_flag);

        self.new_statuses.push(new_status);
    }

    pub fn set_remaining_status_time(&mut self, status_flag: HitFlags, duration: FrameTime) {
        if duration <= 0 {
            self.remove_status(status_flag);
            return;
        }

        // find existing status
        let mut status_iter = self.statuses.iter_mut();
        let status_search = status_iter.find(|status| status.status_flag == status_flag);

        if let Some(status) = status_search {
            status.remaining_time = duration;
        } else {
            // apply as a new status
            self.apply_status(status_flag, duration);
        }
    }

    pub fn input_locked_out(&self, registry: &StatusRegistry) -> bool {
        self.is_dragged() || self.remaining_drag_lockout > 0 || self.is_inactionable(registry)
    }

    pub fn is_dragged(&self) -> bool {
        self.drag.is_some()
    }

    pub fn set_drag(&mut self, drag: Drag) {
        self.drag = Some(drag);
    }

    pub fn take_next_drag_movement(&mut self) -> Direction {
        let Some(drag) = &mut self.drag else {
            return Direction::None;
        };

        if drag.distance == 0 {
            self.end_drag();
            return Direction::None;
        }

        drag.distance -= 1;
        drag.direction
    }

    pub fn take_drag_for_backup(&mut self) -> Option<Drag> {
        self.drag.take()
    }

    pub fn end_drag(&mut self) {
        self.drag = None;

        // adding 1 since it's immediately subtracted
        self.remaining_drag_lockout = DRAG_LOCKOUT + 1;
    }

    pub fn remaining_drag_lockout(&self) -> u8 {
        self.remaining_drag_lockout
    }

    pub fn set_remaining_drag_lockout(&mut self, time: u8) {
        self.remaining_drag_lockout = time;
    }

    pub fn remaining_shake(&self) -> u8 {
        self.remaining_shake
    }

    pub fn start_shake(&mut self) {
        self.remaining_shake = 30;
    }

    pub fn set_remaining_shake(&mut self, remaining: u8) {
        self.remaining_shake = remaining;
    }

    pub fn is_inactionable(&self, registry: &StatusRegistry) -> bool {
        self.remaining_drag_lockout > 0
            || self.statuses.iter().any(|status| {
                registry.inactionable_flags() & status.status_flag != 0 && status.remaining_time > 0
            })
    }

    pub fn is_immobile(&self, registry: &StatusRegistry) -> bool {
        self.drag.is_none()
            && self.statuses.iter().any(|status| {
                registry.immobilizing_flags() & status.status_flag != 0 && status.remaining_time > 0
            })
    }

    pub fn applied_status_flags(&self) -> HitFlags {
        self.statuses
            .iter()
            .fold(0, |acc, status| status.status_flag | acc)
    }

    pub fn remaining_status_time(&self, status_flag: HitFlags) -> FrameTime {
        self.statuses
            .iter()
            .find(|status| status.status_flag == status_flag)
            .map(|status| status.remaining_time)
            .unwrap_or_default()
    }

    pub fn status_lifetime(&self, status_flag: HitFlags) -> Option<FrameTime> {
        self.statuses
            .iter()
            .find(|status| status.status_flag == status_flag && status.remaining_time > 0)
            .map(|status| status.lifetime)
    }

    pub fn remove_statuses(&mut self, status_flags: HitFlags) {
        self.statuses.retain_mut(|status| {
            if status.status_flag & status_flags == 0 {
                return true;
            }

            if let Some(callback) = status.destructor.take() {
                self.ready_destructors.push(callback);
            }

            false
        });

        self.new_statuses
            .retain(|status| status.status_flag & status_flags == 0);

        if status_flags & HitFlag::DRAG != 0 {
            self.drag = None;
            self.remaining_drag_lockout = 0;
        }
    }

    fn remove_status(&mut self, status_flag: HitFlags) {
        self.remove_statuses(status_flag);
    }

    fn take_new_statuses(&mut self) -> Vec<(HitFlags, bool)> {
        self.new_statuses
            .drain(..)
            .map(|status| (status.status_flag, status.reapplied))
            .collect()
    }

    fn take_reapplied_statuses(&mut self) -> Vec<(HitFlags, bool)> {
        self.new_statuses
            .extract_if(.., |status| status.reapplied)
            .map(|status| (status.status_flag, status.reapplied))
            .collect()
    }

    pub fn take_ready_destructors(&mut self) -> Vec<BattleCallback> {
        // append some final statuses
        self.statuses.retain_mut(|status| {
            if status.remaining_time > 0 {
                return true;
            }

            if let Some(callback) = status.destructor.take() {
                self.ready_destructors.push(callback);
            }

            false
        });

        std::mem::take(&mut self.ready_destructors)
    }

    /// Should be called after update_remaining_time() when nearby
    pub fn apply_status_changes(
        registry: &StatusRegistry,
        callbacks: &mut Vec<BattleCallback>,
        entity: &mut Entity,
        living: &mut Living,
        movement: &mut Option<&mut Movement>,
        id: EntityId,
    ) {
        let status_director = &mut living.status_director;

        if status_director.is_dragged() || status_director.remaining_drag_lockout > 0 {
            return;
        }

        // apply new statuses as long as there's no drag lockout
        status_director.apply_new_statuses(registry, entity.time_frozen);

        // status destructors
        callbacks.extend(status_director.take_ready_destructors());

        // new status callbacks
        let statuses = if entity.time_frozen {
            // assuming we're restoring a time freeze backup
            status_director.take_reapplied_statuses()
        } else {
            status_director.take_new_statuses()
        };

        for (hit_flag, reapplied) in statuses {
            if registry.inactionable_flags() & hit_flag != 0
                && let Some(movement) = movement
            {
                // pause movement when we become inactionable
                // we don't want to pause movements after the first frame
                // allows drag + wind to move this entity
                movement.paused = true;
            }

            if let Some(callback) = registry.status_constructor(hit_flag) {
                callbacks.push(BattleCallback::new(
                    move |game_io, resources, simulation, ()| {
                        let Ok(living) = simulation.entities.query_one_mut::<&Living>(id.into())
                        else {
                            return;
                        };

                        if living.status_director.remaining_status_time(hit_flag) <= 0 {
                            // avoid running the constructor for a removed status
                            return;
                        }

                        callback.call(game_io, resources, simulation, (id, reapplied));
                    },
                ));
            }

            // call registered status callbacks
            if let Some(status_callbacks) = living.status_callbacks.get(&hit_flag) {
                callbacks.extend(status_callbacks.iter().cloned());
            }
        }

        if let Some(movement) = movement {
            // unpause movement when we're actionable again
            if !status_director.is_inactionable(registry) {
                movement.paused = false;
            }
        }
    }

    fn apply_new_statuses(&mut self, registry: &StatusRegistry, reapplying: bool) {
        self.resolve_conflicts(registry);

        self.new_statuses.retain(|status| {
            if reapplying && !status.reapplied {
                // ignore for now
                return true;
            }

            let status_flag = status.status_flag;

            let status_search = self
                .statuses
                .iter_mut()
                .find(|status| status.status_flag == status_flag);

            let Some(prev_status) = status_search else {
                // new status
                self.statuses.push(status.clone());
                return true;
            };

            prev_status.remaining_time = status.remaining_time.max(prev_status.remaining_time);
            prev_status.reapplied = status.reapplied;

            false
        });
    }

    fn resolve_conflicts(&mut self, registry: &StatusRegistry) {
        let mut cancelled_statuses = Vec::new();

        // reverse to preserve the newest statuses
        self.new_statuses.reverse();
        self.new_statuses.retain(|status| {
            let flag = status.status_flag;

            for &cancelled_flag in registry.mutual_exclusions_for(flag) {
                cancelled_statuses.push(cancelled_flag);
            }

            !cancelled_statuses.contains(&flag)
        });

        // reverse again to preserve application order
        self.new_statuses.reverse();

        for status_flag in cancelled_statuses {
            // protect the status if we're going to add it again
            let protected = self
                .new_statuses
                .iter()
                .any(|status| status.status_flag == status_flag);

            if !protected {
                self.remove_status(status_flag);
            }
        }
    }

    pub fn update_remaining_time(&mut self) {
        // update remaining time
        for status in &mut self.statuses {
            status.remaining_time -= 1;
            status.lifetime += 1;
        }

        if self.remaining_drag_lockout > 0 {
            self.remaining_drag_lockout -= 1;
        }
    }
}

#[cfg(test)]
mod test {

    use super::*;
    use crate::battle::{RegisterStatusConflictsRequest, RegisterStatusRequest};
    use crate::packages::PackageNamespace;
    use packets::structures::PackageId;

    struct SimplifiedRegisterRequest {
        flag_name: &'static str,
        durations: &'static [FrameTime],
        blocks_actions: bool,
        blocks_mobility: bool,
    }

    fn register_status(registry: &mut StatusRegistry, request: SimplifiedRegisterRequest) -> i64 {
        registry
            .register_status(RegisterStatusRequest {
                namespace: PackageNamespace::BuiltIn, // unused
                package_id: &PackageId::new_blank(),  // unused
                flag_name: &(request.flag_name.into()),
                durations: request.durations,
                blocks_actions: request.blocks_actions,
                blocks_mobility: request.blocks_mobility,
                ailment: false,
                vm_index: 0, // unused
            })
            .unwrap()
    }

    struct SimplifiedConflictsRequest {
        flag: i64,
        mutual_exclusions: &'static [&'static str],
        blocks_flags: &'static [&'static str],
        blocked_by: &'static [&'static str],
    }

    fn register_conflicts(registry: &mut StatusRegistry, request: SimplifiedConflictsRequest) {
        fn str_slice_to_vec(str_slice: &'static [&'static str]) -> Vec<String> {
            str_slice.iter().map(|s| s.to_string()).collect()
        }

        registry.register_conflicts(RegisterStatusConflictsRequest {
            flag: request.flag,
            mutual_exclusions: &str_slice_to_vec(request.mutual_exclusions),
            blocks_flags: &str_slice_to_vec(request.blocks_flags),
            blocked_by: &str_slice_to_vec(request.blocked_by),
        });
    }

    fn build_registry() -> StatusRegistry {
        let mut registry = StatusRegistry::new();

        register_status(
            &mut registry,
            SimplifiedRegisterRequest {
                flag_name: "Flinch",
                durations: &[],
                blocks_actions: false,
                blocks_mobility: false,
            },
        );

        register_status(
            &mut registry,
            SimplifiedRegisterRequest {
                flag_name: "Paralyze",
                durations: &[90],
                blocks_actions: false,
                blocks_mobility: false,
            },
        );

        register_conflicts(
            &mut registry,
            SimplifiedConflictsRequest {
                flag: HitFlag::PARALYZE,
                mutual_exclusions: &["Flinch", "Blind", "Freeze", "Confuse"],
                blocks_flags: &["Flinch", "Flash", "Blind", "Freeze", "Confuse"],
                blocked_by: &[],
            },
        );

        registry
    }

    #[test]
    fn flinch() {
        let registry = build_registry();

        let mut status_director = StatusDirector::default();
        status_director.apply_hit_flags(&registry, HitFlag::FLINCH, &Default::default());
        status_director.apply_new_statuses(&registry, false);

        assert_ne!(status_director.remaining_status_time(HitFlag::FLINCH), 0);
    }

    #[test]
    fn flinch_para() {
        let registry = build_registry();

        let mut status_director = StatusDirector::default();

        status_director.apply_hit_flags(
            &registry,
            HitFlag::FLINCH | HitFlag::PARALYZE,
            &Default::default(),
        );

        status_director.apply_new_statuses(&registry, false);

        assert_eq!(status_director.remaining_status_time(HitFlag::FLINCH), 0);
        assert_eq!(status_director.remaining_status_time(HitFlag::PARALYZE), 90);
    }
}
