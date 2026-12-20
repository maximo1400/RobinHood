//! Soldier weapon stance. SetState requests it, the order dispatcher commits it [bin].
use super::*;
use crate::anim::ids;

impl Ai {
    /// SetAlwaysAttentive (#177, 0x57914d → 0x444440). Turning it off only changes
    /// the default for the next SetState.
    pub(crate) fn set_attentive(&mut self, sprite: usize, on: bool) {
        let Some(i) = self.npc_of(sprite) else { return };
        let n = &mut self.npcs[i];
        if n.role == Role::Civilian {
            return;
        }
        if on && !n.attentive {
            n.weapon_wanted = true;
        }
        n.attentive = on;
    }
}

impl Scene {
    /// Loss of consciousness, wasps and net clear both bytes without a lower order
    /// (0x410b56 / 0x410bad / 0x410bf8) [bin].
    pub(crate) fn drop_weapon(&mut self, sprite: usize) {
        if let Some(i) = self.ai.npc_of(sprite) {
            self.ai.npcs[i].weapon_wanted = false;
        }
        if let Some(m) = self.sprites[sprite].motion.as_deref_mut() {
            m.weapon_ready = false;
        }
    }
}

impl Npc {
    fn short_lower(&self) -> bool {
        matches!(self.sub, dispatch::CALLED_BY_OFFICER..=dispatch::GIVE_REPORT | radio::GROUP_GET_INSTRUCTED
            | radio::CHARLY_SENT..=radio::CHARLY_LISTENING | radio::CHARLY_ANSWER)
    }

    /// Jump tables 0x43542c, 0x435454 and 0x43548c. The saved byte at 0x434e33
    /// is soldier AI +0x346 (AlwaysAttentive) [bin].
    pub(super) fn request_weapon(&mut self) {
        self.weapon_wanted = match (self.main, self.sub) {
            (WONDERING, WASP_IN_ARMOUR | UNDER_NET) => false,
            (WONDERING, WONDERING_WATCHING | MONEY_REACTIONTIME..=LOOTING | WATCHING_WHISTLING) => true,
            (NONE | DEFAULT | WONDERING, _) => self.attentive,
            (SEEKING | FLEEING, SEEKING_GOT_STOP_EVENT) => self.weapon_wanted,
            (SEEKING | FLEEING, radio::LOOKING_AT_CHARLY | SEEKING_HEARDSTEPS_PRE_REACTIONTIME) => self.attentive,
            (SEEKING | FLEEING, _) if self.short_lower() => self.attentive,
            (ATTACKING, 0xbf | 0xc0 | 0xc3) => false,
            _ => true,
        };
    }

    pub(super) fn step_weapon(&self, scene: &mut Scene, tick: u64) {
        let i = self.sprite;
        if scene.actors.get(self.actor).is_none_or(|a| a.kind != ActorKind::Soldier) || scene.sprites[i].hidden
            || scene.npc_busy(i) || scene.shield_raised(i) || self.helpless() || self.main == NONE
        {
            return;
        }
        let s = &mut scene.sprites[i];
        let Some(m) = s.motion.as_deref_mut() else { return };
        if m.anim == crate::actions::ids::CHARGE && m.is_moving()
            || m.climb.transit.is_some() || m.climb.shaft.is_some() || m.climb.pick.is_some()
        {
            return;
        }
        let obj = &s.rhs.objects[s.object];
        let table = obj.anim_table();
        if m.changing_weapon() || matches!(m.anim, 146 | 148) {
            let elapsed = tick.saturating_sub(m.anim_start);
            if elapsed < m.group_ticks(obj) {
                // A pending path uses the mover's frame counter even while standing.
                m.frame = crate::anim::frame_index_at(&obj.groups[m.group], elapsed).unwrap_or(0);
                return;
            }
            // Order completion (0x4a390d, 0x4a3994), also on a missing sequence.
            if m.changing_weapon() {
                m.weapon_ready = m.anim == 141;
            }
            if m.is_moving() {
                m.start_gait(false, obj, table);
            } else {
                m.go_idle(obj, table);
            }
        } else if !m.is_moving() && !matches!(m.anim, ids::IDLE_REST | ids::STAND | 140) {
            return; // a scripted pose or another order owns the sprite
        } else if self.weapon_wanted == m.weapon_ready && (!m.weapon_ready || m.is_moving() || m.anim == 140) {
            return;
        }
        if self.weapon_wanted != m.weapon_ready {
            // FUN_004a5230: short lower for returns to the officer if the bank has it.
            let anim = if self.weapon_wanted {
                141
            } else if self.short_lower() && table.has(233) {
                233
            } else {
                142
            };
            if table.has(anim) {
                m.set_anim(anim, obj, table);
                m.anim_start = tick;
            } else {
                m.weapon_ready = self.weapon_wanted;
            }
        } else if m.weapon_ready && !m.is_moving() && m.anim != 140 && table.has(140) {
            m.go_idle(obj, table);
        }
        s.anim_hold = false;
        sync(s);
    }
}
