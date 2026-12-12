use std::collections::HashMap;

use input_emulation::EmulationHandle;
use input_event::{Event, KeyboardEvent, scancode::Linux};

#[derive(Default)]
pub(super) struct F13Mapping {
    held: HashMap<EmulationHandle, u32>,
}

impl F13Mapping {
    pub(super) fn translate(
        &mut self,
        handle: EmulationHandle,
        mut event: Event,
        enabled: impl FnOnce() -> bool,
    ) -> Event {
        let Event::Keyboard(KeyboardEvent::Key { key, state, .. }) = &mut event else {
            return event;
        };
        if *key != Linux::KeyF13 as u32 {
            return event;
        }
        // Pin the mapping until key-up even if the user toggles the switch.
        *key = match *state {
            1 => *self.held.entry(handle).or_insert_with(|| {
                if enabled() {
                    Linux::KeySysrq as u32
                } else {
                    *key
                }
            }),
            0 => self.held.remove(&handle).unwrap_or(*key),
            _ => *key,
        };
        event
    }

    pub(super) fn forget(&mut self, handle: EmulationHandle) {
        // InputEmulation::destroy releases the already translated pressed keys.
        self.held.remove(&handle);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use input_event::scancode::Windows;

    fn key(code: Linux, state: u8) -> Event {
        Event::Keyboard(KeyboardEvent::Key {
            time: 42,
            key: code as u32,
            state,
        })
    }

    #[test]
    fn preference_is_sampled_once_per_press_and_per_client() {
        let mut mapping = F13Mapping::default();
        let down = key(Linux::KeyF13, 1);
        let up = key(Linux::KeyF13, 0);
        assert_eq!(mapping.translate(1, down, || true), key(Linux::KeySysrq, 1));
        assert_eq!(mapping.translate(2, down, || false), down);
        assert_eq!(
            mapping.translate(1, down, || unreachable!()),
            key(Linux::KeySysrq, 1)
        );
        assert_eq!(
            mapping.translate(1, up, || unreachable!()),
            key(Linux::KeySysrq, 0)
        );
        assert_eq!(mapping.translate(2, up, || unreachable!()), up);
        assert_eq!(mapping.translate(1, down, || false), down);
        assert_eq!(Windows::try_from(Linux::KeySysrq).unwrap() as u32, 0xe037);
    }

    #[test]
    fn disconnect_resets_mapping_and_other_keys_pass_through() {
        let mut mapping = F13Mapping::default();
        for code in [Linux::KeyLeftAlt, Linux::KeySysrq, Linux::KeyF14] {
            let event = key(code, 1);
            assert_eq!(mapping.translate(1, event, || unreachable!()), event);
        }
        let down = key(Linux::KeyF13, 1);
        mapping.translate(1, down, || true);
        mapping.forget(1);
        assert_eq!(mapping.translate(1, down, || false), down);
    }
}
