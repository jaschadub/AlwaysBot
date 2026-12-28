//! The home card: the Home Assistant devices the user picked, by room.
//! What may be used, and what asks first, is `crate::home`'s to say, as
//! for every other way to use them.

use std::collections::BTreeMap;

use super::{short, Block, Button, Card, Line, Value};
use crate::canvas::surface::Tone;
use crate::home::{Act, Device, Home, May, State};

const MAX_SHOWN: usize = 50;

/// The card for `home`, whose devices are as `states` say.
pub fn card(home: &Home, states: &[State]) -> Card {
    let mut rooms: BTreeMap<String, Vec<&Device>> = BTreeMap::new();
    for device in home.devices.iter().take(MAX_SHOWN) {
        rooms.entry(device.area.clone()).or_default().push(device);
    }
    // Devices without a room come last.
    let without = rooms.remove("");
    let named = !rooms.is_empty();
    let mut blocks = Vec::new();
    for (room, mut devices) in rooms.into_iter().chain(without.map(|d| (String::new(), d))) {
        if named {
            let text = match room.as_str() {
                "" => "Elsewhere".to_string(),
                room => short(room, 80),
            };
            blocks.push(Block::Heading { text });
        }
        // What can be used comes before what is only seen.
        devices.sort_by_key(|device| (device.may != May::Use, device.name.to_lowercase()));
        for device in devices {
            let state = states.iter().find(|state| state.id == device.id);
            shown(device, state, &mut blocks);
        }
    }
    if blocks.is_empty() {
        blocks.push(Block::Note {
            text: "Pick the devices to show in Settings, under Home.".to_string(),
        });
    } else if home.devices.len() > MAX_SHOWN {
        blocks.push(Block::Note {
            text: format!("The first {MAX_SHOWN} of {}.", home.devices.len()),
        });
    }
    Card::new(blocks)
}

fn shown(device: &Device, state: Option<&State>, blocks: &mut Vec<Block>) {
    let name = short(&device.name, 80);
    let key = |what: &str| format!("{what}:{}", device.id);
    // Buttons and scenes are "unknown" until first used.
    let there = state.filter(|state| state.state != "unavailable");
    let detail = match there {
        Some(state) if state.known() => state.describe(),
        Some(_) => String::new(),
        None => "not reachable".to_string(),
    };
    let (Some(state), May::Use) = (there, device.may) else {
        blocks.push(Block::Line(Line {
            detail,
            ..Line::new(key("see"), name)
        }));
        return;
    };
    match device.kind() {
        "light" | "switch" | "fan" | "input_boolean" | "media_player" | "humidifier" => {
            let on = !matches!(state.state.as_str(), "off" | "standby" | "unknown");
            // The switch says on or off itself.
            let detail = match detail.as_str() {
                "on" | "off" => "",
                other => other.strip_prefix("on, ").unwrap_or(other),
            };
            let level = state.brightness.filter(|_| on && device.kind() == "light");
            blocks.push(Block::Switch {
                key: key("power"),
                label: name.clone(),
                detail: asks(device, if on { Act::Off } else { Act::On })
                    .unwrap_or(if level.is_some() { "" } else { detail })
                    .to_string(),
                on,
            });
            if let Some(brightness) = level {
                blocks.push(Block::Slider {
                    key: key("set"),
                    label: String::new(),
                    detail: format!("{name}, brightness"),
                    value: (brightness / 255.0 * 100.0).round().clamp(1.0, 100.0),
                    min: 1.0,
                    max: 100.0,
                    step: 1.0,
                    unit: "%".to_string(),
                });
            }
        }
        "climate" if state.target.is_some() => {
            let target = state.target.unwrap_or_default();
            let warm = target >= 45.0;
            let heat = match state.measured {
                Some(now) => format!("{}, {now}° now", state.word()),
                None => state.word(),
            };
            blocks.push(Block::Stepper {
                key: key("set_temperature"),
                label: name,
                detail: heat,
                value: target,
                min: if warm { 45.0 } else { 5.0 },
                max: if warm { 95.0 } else { 35.0 },
                step: if warm { 1.0 } else { 0.5 },
                unit: "°".to_string(),
            });
        }
        _ => {
            let mut line = Line::new(key("see"), name);
            line.detail = detail;
            if matches!(
                state.state.as_str(),
                "unlocked" | "open" | "opening" | "jammed"
            ) {
                line.tone = Tone::Caution;
            }
            line.buttons = actions(device, state)
                .iter()
                .filter_map(|(what, label)| {
                    let act = Act::parse(what, None).ok()?;
                    device.call(act)?;
                    let label = match device.needs_yes(act) {
                        true => format!("{label}…"),
                        false => (*label).to_string(),
                    };
                    Some(Button::new(key(what), label))
                })
                .collect();
            blocks.push(Block::Line(line));
        }
    }
}

fn asks(device: &Device, act: Act) -> Option<&'static str> {
    device.needs_yes(act).then_some("asks first")
}

/// What makes sense to press, by how the device is.
fn actions(device: &Device, state: &State) -> &'static [(&'static str, &'static str)] {
    match (device.kind(), state.state.as_str()) {
        ("lock", "locked") => &[("unlock", "Unlock")],
        ("lock", _) => &[("lock", "Lock")],
        ("cover" | "valve", "open") => &[("close", "Close")],
        ("cover" | "valve", "closed") => &[("open", "Open")],
        ("cover" | "valve", _) => &[("open", "Open"), ("stop", "Stop"), ("close", "Close")],
        ("alarm_control_panel", "disarmed") => &[("arm", "Arm"), ("arm_home", "Arm at home")],
        ("alarm_control_panel", _) => &[("disarm", "Disarm")],
        ("vacuum", "cleaning") => &[("stop", "Stop"), ("dock", "Send back")],
        ("vacuum", _) => &[("start", "Start")],
        ("scene" | "script" | "button" | "input_button", _) => &[("start", "Start")],
        _ => &[],
    }
}

/// The device and what to do with it, for a press on the card. Only what
/// the user picked for use, whatever the page sends.
pub fn pressed(home: &Home, key: &str, value: &Value) -> Result<(Device, Act), String> {
    let (what, id) = key.split_once(':').ok_or("There is no such button.")?;
    let device = home
        .device(id)
        .filter(|device| device.may == May::Use)
        .ok_or("That device is not picked for use.")?;
    let act = match (what, value) {
        ("power", Value::On(true)) => Act::On,
        ("power", Value::On(false)) => Act::Off,
        (what, Value::Number(number)) => Act::parse(what, Some(*number))?,
        (what, _) => Act::parse(what, None)?,
    };
    if device.call(act).is_none() {
        return Err(format!("{} cannot do that.", device.name));
    }
    Ok((device.clone(), act))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn device(id: &str, name: &str, area: &str, may: May) -> Device {
        Device {
            id: id.to_string(),
            name: name.to_string(),
            area: area.to_string(),
            may,
            ..Device::default()
        }
    }

    fn house() -> (Home, Vec<State>) {
        let home = Home {
            devices: vec![
                device("light.desk", "Desk lamp", "Office", May::Use),
                device("climate.hall", "Heating", "Hall", May::Use),
                device("lock.front", "Front door", "Hall", May::Use),
                device("switch.pump", "Pump", "", May::See),
                device("scene.movie", "Movie night", "", May::Use),
            ],
            ..Home::default()
        };
        let states = [
            json!({"entity_id": "light.desk", "state": "on", "attributes": {"brightness": 102}}),
            json!({"entity_id": "climate.hall", "state": "heat",
                "attributes": {"temperature": 20.5, "current_temperature": 19}}),
            json!({"entity_id": "lock.front", "state": "locked"}),
            json!({"entity_id": "switch.pump", "state": "off"}),
            json!({"entity_id": "scene.movie", "state": "unknown"}),
        ];
        let states = states.iter().filter_map(State::read).collect();
        (home, states)
    }

    #[test]
    fn devices_come_by_room_with_what_they_can_do() {
        let (home, states) = house();
        let card = card(&home, &states);
        assert_eq!(card.check(), Ok(()));
        let headings: Vec<_> = card
            .blocks
            .iter()
            .filter_map(|block| match block {
                Block::Heading { text } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(headings, ["Hall", "Office", "Elsewhere"]);
        assert!(card.blocks.iter().any(
            |b| matches!(b, Block::Slider { key, value, .. } if key == "set:light.desk" && *value == 40.0)
        ));
        assert!(card.blocks.iter().any(
            |b| matches!(b, Block::Stepper { value, step, .. } if *value == 20.5 && *step == 0.5)
        ));
        let door = card.line("see:lock.front").unwrap();
        assert_eq!(door.buttons, [Button::new("unlock:lock.front", "Unlock…")]);
        let pump = card.line("see:switch.pump").unwrap();
        assert!(pump.buttons.is_empty() && pump.detail == "off");
        assert_eq!(card.line("see:scene.movie").unwrap().buttons.len(), 1);
        // Out of reach, nothing can be pressed.
        let gone = super::card(&home, &[]);
        assert_eq!(gone.line("see:light.desk").unwrap().detail, "not reachable");
    }

    #[test]
    fn a_press_reaches_only_what_was_picked_for_use() {
        let (home, _) = house();
        let press = |key: &str, value: Value| pressed(&home, key, &value).map(|(_, act)| act);
        assert_eq!(press("power:light.desk", Value::On(false)), Ok(Act::Off));
        assert_eq!(
            press("set:light.desk", Value::Number(30.0)),
            Ok(Act::Level(30))
        );
        assert_eq!(
            press("set_temperature:climate.hall", Value::Number(21.0)),
            Ok(Act::Degrees(21.0))
        );
        assert_eq!(press("unlock:lock.front", Value::None), Ok(Act::Unlock));
        assert!(press("power:switch.pump", Value::On(true)).is_err());
        assert!(press("power:light.other", Value::On(true)).is_err());
        assert!(press("lock:light.desk", Value::None).is_err());
        assert!(press("set:light.desk", Value::Number(900.0)).is_err());
    }
}
