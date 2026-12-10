//! Controller profiles: the data model and the on-disk store.
//!
//! Every struct is `#[serde(default)]`, so a file that sets only some
//! fields (the shipped defaults, or one edited by hand) loads with the rest
//! filled in; unknown fields are ignored.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use ds_proto::input::Button;
use ds_proto::TriggerEffect;
use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------- lighting

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LightMode {
    #[default]
    Static,
    Rainbow,
    Breathing,
    Strobe,
    Battery,
    Off,
    /// Green, yellow, and red from system-audio loudness.
    Audio,
}

fn default_audio_quiet() -> [u8; 3] {
    [40, 200, 80]
}
fn default_audio_medium() -> [u8; 3] {
    [255, 196, 0]
}
fn default_audio_loud() -> [u8; 3] {
    [255, 32, 32]
}
fn default_audio_medium_at() -> u8 {
    12
}
fn default_audio_loud_at() -> u8 {
    35
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlayerLeds {
    Player(u8),
    Custom(u8),
    Battery,
    Off,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LedBrightness {
    High,
    Medium,
    Low,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MuteLed {
    Off,
    On,
    Pulse,
    /// Lit while the mute button toggle is engaged (press Mute to flip).
    Toggle,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Lighting {
    pub mode: LightMode,
    pub color: [u8; 3],
    /// Second color: breathing fades between `color` and this; strobe alternates.
    pub color2: [u8; 3],
    /// 0..=100
    pub brightness: u8,
    /// 0..=1, animation speed.
    pub speed: f32,
    pub player_leds: PlayerLeds,
    pub led_brightness: LedBrightness,
    pub mute_led: MuteLed,
    pub low_battery_flash: bool,
    pub low_battery_threshold: u8,
    pub low_battery_color: [u8; 3],
    /// Quiet / medium / loud colours for [`LightMode::Audio`].
    #[serde(default = "default_audio_quiet")]
    pub audio_quiet: [u8; 3],
    #[serde(default = "default_audio_medium")]
    pub audio_medium: [u8; 3],
    #[serde(default = "default_audio_loud")]
    pub audio_loud: [u8; 3],
    /// Percent of full scale where the bar leaves the quiet colour.
    #[serde(default = "default_audio_medium_at")]
    pub audio_medium_at: u8,
    /// Percent of full scale where the bar becomes the loud colour.
    #[serde(default = "default_audio_loud_at")]
    pub audio_loud_at: u8,
    /// Blend the static, breathing or strobe color into
    /// `battery_fade_color` as the battery drains, like DS4Windows' "color
    /// by battery". Off by default.
    pub battery_fade: bool,
    /// The color at an empty battery.
    pub battery_fade_color: [u8; 3],
    /// Its brightness, 0..=100, apart from the main one so the warning end
    /// can be brighter.
    pub battery_fade_brightness: u8,
    /// Battery percent where the blend starts; at 0 % it is all
    /// `battery_fade_color`. 100 blends across the whole charge.
    pub battery_fade_from: u8,
}

impl Default for Lighting {
    fn default() -> Self {
        Lighting {
            mode: LightMode::Static,
            color: [0x2D, 0x7F, 0xF9],
            color2: [0x00, 0x00, 0x00],
            brightness: 80,
            speed: 0.5,
            player_leds: PlayerLeds::Player(1),
            led_brightness: LedBrightness::High,
            mute_led: MuteLed::Off,
            low_battery_flash: true,
            low_battery_threshold: 15,
            low_battery_color: [0xFF, 0x30, 0x20],
            audio_quiet: default_audio_quiet(),
            audio_medium: default_audio_medium(),
            audio_loud: default_audio_loud(),
            audio_medium_at: default_audio_medium_at(),
            audio_loud_at: default_audio_loud_at(),
            battery_fade: false,
            battery_fade_color: [0xFF, 0x30, 0x20],
            battery_fade_brightness: 100,
            battery_fade_from: 100,
        }
    }
}

// ---------------------------------------------------------------- triggers / rumble

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Triggers {
    pub left: TriggerEffect,
    pub right: TriggerEffect,
    /// L2's effect plays only while R2 is held, and R2's only while L2 is
    /// (issue 62), as games that aim with one trigger and shoot with the
    /// other do, so menus don't fight back. Only the profile's own effect
    /// waits; a game's or a mod's plays as sent. Off: always, as before.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub left_needs_r2: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub right_needs_l2: bool,
    /// How far the other trigger has to be pulled to count as held, in
    /// percent of its travel.
    #[serde(skip_serializing_if = "is_default_hold_at")]
    pub hold_at: u8,
}

pub const DEFAULT_HOLD_AT: u8 = 10;

fn is_default_hold_at(v: &u8) -> bool {
    *v == DEFAULT_HOLD_AT
}

impl Default for Triggers {
    fn default() -> Self {
        Triggers {
            left: TriggerEffect::Off,
            right: TriggerEffect::Off,
            left_needs_r2: false,
            right_needs_l2: false,
            hold_at: DEFAULT_HOLD_AT,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rumble {
    /// Motor power reduction, 0..=7 in 12.5 % steps; 0 is full power. The
    /// same encoding as the output report's nibble, dualsensectl's
    /// attenuation, and DS4Windows' haptic power level.
    pub power_reduction: u8,
    /// Firmware "improved rumble emulation".
    pub enhanced: bool,
    /// Classic rumble (a game's or a test's) always goes to the
    /// controller's own rumble emulation, even while haptics stream, where
    /// it would otherwise be played as haptics (issue 43). The firmware
    /// takes the actuators while it rumbles, so streamed haptics pause
    /// until the rumble stops. Left out of the JSON while off, so saved
    /// profiles stay as they were.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub always_classic: bool,
}

impl Default for Rumble {
    fn default() -> Self {
        Rumble {
            power_reduction: 0,
            enhanced: true,
            always_classic: false,
        }
    }
}

// ---------------------------------------------------------------- haptics

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AudioSource {
    /// Event haptics only (buttons, triggers, rumble).
    None,
    /// Whatever the PC is playing (WASAPI loopback).
    SystemAudio,
}

/// The controller speaker's own amplifier: the output report's preamp gain.
/// Louder is the default, also for profiles saved before the setting: with
/// Normal, games that sound right on a wired DualSense were quiet over
/// Bluetooth, and Louder was clearly louder without distorting (DualSense
/// Edge, firmware 2.17, Animal Well).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpeakerAmp {
    Normal,
    #[default]
    Louder,
    Loudest,
}

impl SpeakerAmp {
    /// Normal is Linux's +6 dB; the others are the next two steps of the
    /// 3-bit field, not measured.
    pub fn preamp(self) -> u8 {
        match self {
            SpeakerAmp::Normal => ds_proto::output::SPEAKER_PREAMP_DEFAULT,
            SpeakerAmp::Louder => 3,
            SpeakerAmp::Loudest => 4,
        }
    }
}

/// Buffer length for sound streamed to a Bluetooth DualSense: PC audio
/// (`prime_windows`) and a game's audio through the virtual DualSense
/// (`haptics::game`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Latency {
    Short,
    Medium,
    Long,
}

impl Latency {
    /// FIFO target in packet windows (10.667 ms each).
    pub fn prime_windows(self) -> usize {
        match self {
            Latency::Short => 1,
            Latency::Medium => 2,
            Latency::Long => 4,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ButtonHaptics {
    pub enabled: bool,
    /// 0..=1
    pub intensity: f32,
    pub frequency: f32,
    pub duration_ms: f32,
}

impl Default for ButtonHaptics {
    fn default() -> Self {
        ButtonHaptics {
            enabled: false,
            intensity: 0.5,
            frequency: 170.0,
            duration_ms: 45.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TriggerHaptics {
    pub enabled: bool,
    pub intensity: f32,
    pub frequency: f32,
}

impl Default for TriggerHaptics {
    fn default() -> Self {
        TriggerHaptics {
            enabled: false,
            intensity: 0.4,
            frequency: 80.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Haptics {
    /// Stream PCM haptics over Bluetooth.
    pub enabled: bool,
    pub source: AudioSource,
    /// Output device to capture; empty is the Windows default.
    pub device: String,
    pub gain: f32,
    pub low_pass_hz: f32,
    pub high_pass_hz: f32,
    /// Keep left/right separate; off sends a mono mix to both actuators.
    pub stereo: bool,
    pub latency: Latency,
    pub buttons: ButtonHaptics,
    pub triggers: TriggerHaptics,
    /// How strongly classic rumble requests are rendered as haptics.
    pub rumble_intensity: f32,
    /// Always play rumble on the PCM stream ("rumble to haptics").
    /// Off, rumble goes to the controller's own rumble emulation unless
    /// something else is streaming.
    pub rumble_as_haptics: bool,
    /// Controller speaker volume over Bluetooth, 0..=100; 0 keeps it off.
    pub speaker_volume: u8,
    /// The speaker's amplifier (not the headset jack).
    pub speaker_amp: SpeakerAmp,
    /// Also play the captured PC audio on the controller speaker.
    pub pc_audio_on_speaker: bool,
    /// Send speaker audio to a headset in the controller's jack instead,
    /// while one is plugged in.
    pub headset_when_plugged: bool,
    /// Sound on a DualShock 4 over Bluetooth.
    pub ds4_audio: Ds4Audio,
}

impl Default for Haptics {
    fn default() -> Self {
        Haptics {
            enabled: true,
            source: AudioSource::None,
            device: String::new(),
            gain: 1.6,
            low_pass_hz: 650.0,
            high_pass_hz: 25.0,
            stereo: true,
            latency: Latency::Medium,
            buttons: ButtonHaptics::default(),
            triggers: TriggerHaptics::default(),
            rumble_intensity: 1.0,
            rumble_as_haptics: false,
            // What games ask for over USB (Animal Well sends 0x64, the top
            // of the range Linux found accepted).
            speaker_volume: 100,
            speaker_amp: SpeakerAmp::Louder,
            pc_audio_on_speaker: false,
            headset_when_plugged: true,
            ds4_audio: Ds4Audio::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ds4AudioOutput {
    #[default]
    Speaker,
    Headphones,
}

/// Sound on a DualShock 4's speaker or headphone jack over Bluetooth (SBC,
/// report `0x17`). Off by default: until a source is turned on, the
/// controller gets exactly the reports it got before.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ds4Audio {
    /// Play the captured PC audio.
    pub pc_audio: bool,
    /// Play a game's speaker channels from the virtual DualSense (also
    /// needs the virtual output's game speaker on).
    pub game_speaker: bool,
    pub output: Ds4AudioOutput,
    /// 0..=100; 0 keeps it off.
    pub volume: u8,
}

impl Default for Ds4Audio {
    fn default() -> Self {
        Ds4Audio {
            pc_audio: false,
            game_speaker: false,
            output: Ds4AudioOutput::Speaker,
            volume: 80,
        }
    }
}

// ---------------------------------------------------------------- microphone

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MicrophoneSource {
    /// The controller selects a headset microphone when connected.
    #[default]
    Auto,
    BuiltIn,
    Headset,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Microphone {
    /// Expose Bluetooth microphone audio through the virtual DualSense.
    pub enabled: bool,
    pub muted: bool,
    pub source: MicrophoneSource,
    /// Software gain; 100 is unity. Runtime clamps imported profiles.
    pub gain_percent: u16,
    /// Use the physical Mute button as a real capture mute.
    pub mute_button: bool,
}

impl Default for Microphone {
    fn default() -> Self {
        Self {
            enabled: false,
            muted: false,
            source: MicrophoneSource::Auto,
            gain_percent: 100,
            mute_button: true,
        }
    }
}

// ---------------------------------------------------------------- input modes

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TouchMode {
    /// Touchpad left to the game.
    Passthrough,
    /// Touchpad drives the Windows cursor.
    Mouse,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Touchpad {
    pub mode: TouchMode,
    pub sensitivity: f32,
    pub acceleration: f32,
    pub tap_to_click: bool,
    pub click_to_click: bool,
    /// Physical click on the right half is a right click.
    pub right_half_right_click: bool,
    pub two_finger_scroll: bool,
    pub scroll_speed: f32,
    pub natural_scroll: bool,
}

impl Default for Touchpad {
    fn default() -> Self {
        Touchpad {
            mode: TouchMode::Passthrough,
            sensitivity: 1.0,
            acceleration: 0.0,
            tap_to_click: true,
            click_to_click: true,
            right_half_right_click: false,
            two_finger_scroll: true,
            scroll_speed: 1.0,
            natural_scroll: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GyroMode {
    Off,
    Mouse,
    /// Turning speed drives the virtual controller's right stick, for games
    /// that ignore the mouse while a controller is in use.
    RightStick,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GyroActivation {
    Always,
    WhileHeld(Button),
    WhileNotHeld(Button),
    Toggle(Button),
    /// While a finger is on this third of the touchpad (Touchpad Left,
    /// Center, or Right), with no click needed.
    WhileTouched(Button),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GyroAxis {
    /// Turn the controller flat (yaw) to move horizontally.
    Yaw,
    /// Lean the controller (roll) to move horizontally.
    Roll,
    /// Both, for a "player space" feel.
    Combined,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Gyro {
    pub mode: GyroMode,
    pub activation: GyroActivation,
    /// Pixels per degree of rotation.
    pub sensitivity: f32,
    /// Vertical multiplier on top of `sensitivity`.
    pub vertical_ratio: f32,
    pub axis: GyroAxis,
    pub invert_x: bool,
    pub invert_y: bool,
    /// Degrees per second below which small motion is softened.
    pub deadzone: f32,
    /// 0..=1, smoothing for slow motion.
    pub smoothing: f32,
    /// Extra speed for fast flicks, 0 = none.
    pub acceleration: f32,
    /// Right stick output: degrees per second that tilt the stick fully.
    pub stick_speed: f32,
    /// Right stick output: 0..=0.5, where the stick starts once the gyro
    /// moves, to step over the game's own deadzone.
    pub stick_min: f32,
    /// Right stick output: 1..=3, the game's stick response curve to undo,
    /// so slow turns aren't slowed further. 1 = linear.
    pub stick_curve: f32,
    /// Right stick output: the part of a turn faster than full tilt is
    /// kept and played out at full tilt afterwards, so the game turns as
    /// far as the controller did. Off = the stick just stays at full tilt.
    pub angle_catchup: bool,
}

impl Default for Gyro {
    fn default() -> Self {
        Gyro {
            mode: GyroMode::Off,
            activation: GyroActivation::WhileHeld(Button::L2),
            sensitivity: 12.0,
            vertical_ratio: 1.0,
            axis: GyroAxis::Yaw,
            invert_x: false,
            invert_y: false,
            deadzone: 1.2,
            smoothing: 0.35,
            acceleration: 0.0,
            stick_speed: 120.0,
            stick_min: 0.0,
            stick_curve: 1.0,
            angle_catchup: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StickMode {
    Passthrough,
    Mouse,
    Scroll,
    Wasd,
    Arrows,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StickSettings {
    pub mode: StickMode,
    /// 0..=1 of full deflection.
    pub deadzone: f32,
    /// Pixels per second at full deflection.
    pub mouse_speed: f32,
    /// Response exponent, 1 = linear.
    pub curve: f32,
    pub scroll_speed: f32,
    /// Direction-key threshold, 0..=1.
    pub key_threshold: f32,
}

impl Default for StickSettings {
    fn default() -> Self {
        StickSettings {
            mode: StickMode::Passthrough,
            deadzone: 0.12,
            mouse_speed: 1400.0,
            curve: 1.8,
            scroll_speed: 1.0,
            key_threshold: 0.5,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[derive(Default)]
pub struct Sticks {
    pub left: StickSettings,
    pub right: StickSettings,
}

// ---------------------------------------------------------------- mappings

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
    Back,
    Forward,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MediaKey {
    PlayPause,
    Next,
    Previous,
    Stop,
    VolumeUp,
    VolumeDown,
    Mute,
}

impl MediaKey {
    pub const ALL: [MediaKey; 7] = [
        MediaKey::PlayPause,
        MediaKey::Next,
        MediaKey::Previous,
        MediaKey::Stop,
        MediaKey::VolumeUp,
        MediaKey::VolumeDown,
        MediaKey::Mute,
    ];
    pub fn vk(self) -> u16 {
        match self {
            MediaKey::PlayPause => 0xB3,
            MediaKey::Next => 0xB0,
            MediaKey::Previous => 0xB1,
            MediaKey::Stop => 0xB2,
            MediaKey::VolumeUp => 0xAF,
            MediaKey::VolumeDown => 0xAE,
            MediaKey::Mute => 0xAD,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            MediaKey::PlayPause => "Play / pause",
            MediaKey::Next => "Next track",
            MediaKey::Previous => "Previous track",
            MediaKey::Stop => "Stop",
            MediaKey::VolumeUp => "Volume up",
            MediaKey::VolumeDown => "Volume down",
            MediaKey::Mute => "Mute audio",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[derive(Default)]
pub enum Action {
    #[default]
    None,
    Key {
        vk: u16,
        #[serde(default)]
        ctrl: bool,
        #[serde(default)]
        shift: bool,
        #[serde(default)]
        alt: bool,
        #[serde(default)]
        win: bool,
    },
    Mouse {
        button: MouseButton,
    },
    ScrollUp,
    ScrollDown,
    Media {
        key: MediaKey,
    },
    NextProfile,
    PreviousProfile,
    ToggleGyroMouse,
    /// Turn the gyro off whatever the activation rule, or back to the
    /// profile's own rule. Unlike `ToggleGyroMouse`, whose "on" means
    /// always on, this keeps the rule (hold, toggle, touch) in charge.
    ToggleGyroEnabled,
    ToggleTouchpadMouse,
    Run {
        path: String,
    },
    /// Type a line of text, as if typed on the keyboard, once per gesture.
    Text {
        text: String,
    },
    /// Switch this controller to a named profile.
    Profile {
        name: String,
    },
    /// Use a named profile only while the mapping's buttons are held. On
    /// release the controller goes back to the profile it would use without
    /// the hold, or switches to `then` when that is set.
    HoldProfile {
        name: String,
        /// Profile to switch to on release; empty goes back.
        #[serde(default)]
        then: String,
        /// The held buttons also do their own mappings in the held profile,
        /// as if pressed when it starts. Off keeps the press from leaking
        /// into the held profile; left out of the JSON while off, so saved
        /// profiles stay as they were.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        press: bool,
    },
    /// Press a button on the virtual controller (needs one active).
    Gamepad {
        button: Button,
    },
    /// Press an Xbox controller button: on the virtual Xbox 360 pad, or,
    /// when the profile has none, on a helper pad plugged in for the press
    /// (see `virt::companion`), so the Xbox button reaches Windows.
    Xbox {
        button: XboxPadButton,
    },
    /// Drop the Bluetooth link, which powers the controller off. A controller
    /// plugged in over USB stays on.
    TurnOffController,
    /// Show the battery overlay (see `battery_overlay`) in a screen corner
    /// for a few seconds.
    ShowBatteryOverlay {
        #[serde(default)]
        corner: crate::settings::OverlayCorner,
        #[serde(default = "overlay_ms")]
        ms: u32,
    },
}

fn overlay_ms() -> u32 {
    crate::battery_overlay::DEFAULT_MS
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum XboxPadButton {
    Guide,
    A,
    B,
    X,
    Y,
    LB,
    RB,
    LT,
    RT,
    View,
    Menu,
    LS,
    RS,
    Up,
    Down,
    Left,
    Right,
}

impl XboxPadButton {
    pub const ALL: [XboxPadButton; 17] = [
        XboxPadButton::Guide,
        XboxPadButton::A,
        XboxPadButton::B,
        XboxPadButton::X,
        XboxPadButton::Y,
        XboxPadButton::LB,
        XboxPadButton::RB,
        XboxPadButton::LT,
        XboxPadButton::RT,
        XboxPadButton::View,
        XboxPadButton::Menu,
        XboxPadButton::LS,
        XboxPadButton::RS,
        XboxPadButton::Up,
        XboxPadButton::Down,
        XboxPadButton::Left,
        XboxPadButton::Right,
    ];
    pub fn label(self) -> &'static str {
        match self {
            XboxPadButton::Guide => "Xbox",
            XboxPadButton::A => "A",
            XboxPadButton::B => "B",
            XboxPadButton::X => "X",
            XboxPadButton::Y => "Y",
            XboxPadButton::LB => "LB",
            XboxPadButton::RB => "RB",
            XboxPadButton::LT => "LT",
            XboxPadButton::RT => "RT",
            XboxPadButton::View => "View",
            XboxPadButton::Menu => "Menu",
            XboxPadButton::LS => "Left stick",
            XboxPadButton::RS => "Right stick",
            XboxPadButton::Up => "D-pad up",
            XboxPadButton::Down => "D-pad down",
            XboxPadButton::Left => "D-pad left",
            XboxPadButton::Right => "D-pad right",
        }
    }
    /// The DualSense button in the same place; the Xbox 360 report is
    /// built from the DualSense layout.
    pub fn pad_button(self) -> Button {
        match self {
            XboxPadButton::Guide => Button::Ps,
            XboxPadButton::A => Button::Cross,
            XboxPadButton::B => Button::Circle,
            XboxPadButton::X => Button::Square,
            XboxPadButton::Y => Button::Triangle,
            XboxPadButton::LB => Button::L1,
            XboxPadButton::RB => Button::R1,
            XboxPadButton::LT => Button::L2,
            XboxPadButton::RT => Button::R2,
            XboxPadButton::View => Button::Create,
            XboxPadButton::Menu => Button::Options,
            XboxPadButton::LS => Button::L3,
            XboxPadButton::RS => Button::R3,
            XboxPadButton::Up => Button::DpadUp,
            XboxPadButton::Down => Button::DpadDown,
            XboxPadButton::Left => Button::DpadLeft,
            XboxPadButton::Right => Button::DpadRight,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Gesture {
    /// While the button is down.
    Press,
    /// Held longer than the long-press time.
    LongPress,
    /// Two presses inside the double-tap window.
    DoubleTap,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum HoldStyle {
    /// Output is held while the gesture is held.
    Hold,
    /// One short click per activation.
    Tap,
    /// Repeats while held.
    Turbo,
    /// First activation holds, second releases.
    Toggle,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mapping {
    pub enabled: bool,
    pub button: Button,
    /// Buttons that must be held together with `button` (a combo).
    pub with: Vec<Button>,
    /// Hide the button(s) from the virtual controller, so the game never
    /// sees them. A combo hides its buttons only while the combo is held.
    pub mute: bool,
    pub gesture: Gesture,
    pub mode: HoldStyle,
    pub action: Action,
    pub turbo_ms: u32,
    /// Turbo only: each interval comes out up to this much shorter or
    /// longer, at random, so the presses don't land like a metronome.
    /// 0 (the default) keeps every interval exactly `turbo_ms`.
    pub turbo_variation_ms: u32,
    pub long_ms: u32,
    pub double_ms: u32,
}

impl Mapping {
    /// Every button the mapping listens to.
    pub fn buttons(&self) -> impl Iterator<Item = Button> + '_ {
        std::iter::once(self.button)
            .chain(self.with.iter().copied().filter(move |b| *b != self.button))
    }
    pub fn is_combo(&self) -> bool {
        self.with.iter().any(|b| *b != self.button)
    }
}

impl Default for Mapping {
    fn default() -> Self {
        Mapping {
            enabled: true,
            button: Button::Cross,
            with: Vec::new(),
            mute: false,
            gesture: Gesture::Press,
            mode: HoldStyle::Hold,
            action: Action::None,
            turbo_ms: 80,
            turbo_variation_ms: 0,
            long_ms: 500,
            double_ms: 400,
        }
    }
}

// ---------------------------------------------------------------- virtual controller

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum VirtualKind {
    /// Games see the physical controller.
    Off,
    Xbox360,
    /// A USB DualSense with the audio endpoint for game haptics.
    DualSense,
    /// A wired DualShock 4, for games that show PlayStation
    /// prompts only for one.
    DualShock4,
}

impl VirtualKind {
    pub fn label(self) -> &'static str {
        match self {
            VirtualKind::Off => "Off (native)",
            VirtualKind::Xbox360 => "Xbox 360",
            VirtualKind::DualSense => "DualSense",
            VirtualKind::DualShock4 => "DualShock 4",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeadzoneShape {
    None,
    /// Inside a circle of `size` percent the stick reads centered.
    Radial,
    /// Each axis is centered independently inside `size` percent.
    Axial,
    /// Inner and outer zones with a response curve; see `CurveDeadzone`.
    Curve,
}

/// A scaled radial deadzone: the stick reads centered inside the inner zone,
/// full past the outer zone, and is rescaled in between, then shaped by a
/// response curve.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CurveDeadzone {
    // The six controls are DS4Windows' stick settings (Ryochan7/DS4Windows):
    // dead zone, max zone, sensitivity curve, anti-dead zone, square stick,
    // and max output. The math below is DSZ's own.
    /// Inner zone, percent of full deflection.
    pub inner: f32,
    /// Outer zone, percent: deflection past it reads as full.
    pub outer: f32,
    /// Response curve, -6..=6: 0 is linear, below 0 gentler near the
    /// center, above 0 quicker.
    pub response: f32,
    /// Output just past the inner zone, percent, for games that add a
    /// deadzone of their own.
    pub lift: f32,
    /// Stretch the circle to the square, so the corners reach full X and Y.
    pub square_corners: bool,
    /// Largest output, percent.
    pub max_output: f32,
    /// What shapes the rescaled stick: the `response` slider or `bezier`.
    pub kind: CurveKind,
    /// The Bezier curve in use when `kind` is `Bezier`.
    pub bezier: BezierPoints,
    /// The user's own curves, Custom 1 to 3.
    pub custom: [BezierPoints; 3],
    /// 1..=3 while a custom slot is picked, so edits are saved to it; 0
    /// otherwise.
    pub slot: u8,
    /// The custom slot, 0..=2, that editing a preset saves to: the last
    /// one picked.
    pub last_slot: u8,
}

impl Default for CurveDeadzone {
    fn default() -> Self {
        CurveDeadzone {
            inner: 7.0,
            outer: 96.0,
            response: 0.0,
            lift: 0.0,
            square_corners: true,
            max_output: 100.0,
            kind: CurveKind::Response,
            bezier: BezierPoints::GLIDE,
            custom: [BezierPoints::GLIDE; 3],
            slot: 0,
            last_slot: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CurveKind {
    /// The single `response` slider.
    #[default]
    Response,
    /// A cubic Bezier from (0, 0) to (1, 1) through two control points.
    Bezier,
}

/// The two control points of a cubic Bezier from (0, 0) to (1, 1): x is the
/// stick past the inner zone, y the output, both 0..=1.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BezierPoints {
    pub x1: f32,
    pub y1: f32,
    pub x2: f32,
    pub y2: f32,
}

impl Default for BezierPoints {
    fn default() -> Self {
        BezierPoints::GLIDE
    }
}

impl BezierPoints {
    pub const fn new(x1: f32, y1: f32, x2: f32, y2: f32) -> Self {
        BezierPoints { x1, y1, x2, y2 }
    }
    pub const LINEAR: Self = Self::new(0.0, 0.0, 1.0, 1.0);
    pub const GLIDE: Self = Self::new(0.30, 0.12, 0.70, 0.45);

    /// Every point inside 0..=1; a NaN reads as the linear curve's point.
    pub fn clamped(self) -> Self {
        let c = |v: f32, d: f32| if v.is_nan() { d } else { v.clamp(0.0, 1.0) };
        Self::new(c(self.x1, 0.0), c(self.y1, 0.0), c(self.x2, 1.0), c(self.y2, 1.0))
    }
}

/// Ready-made Bezier curves. The names are English here and translated in
/// the UI.
pub const BEZIER_PRESETS: [(&str, BezierPoints); 10] = [
    ("Linear", BezierPoints::LINEAR),
    // Glide: the curves of the owner's Weighty Aim (Kabosune/portable-mods).
    ("Glide Precise", BezierPoints::new(0.40, 0.16, 0.70, 0.40)),
    ("Glide", BezierPoints::GLIDE),
    ("Glide Balanced", BezierPoints::new(0.20, 0.07, 0.84, 0.64)),
    ("Glide Responsive", BezierPoints::new(0.25, 0.15, 0.70, 0.60)),
    // The numbers of DS4Windows' Bezier presets (schmaldeo/DS4Windows).
    ("Enhanced Precision", BezierPoints::new(0.70, 0.28, 1.00, 1.00)),
    ("Ease-in Quadratic", BezierPoints::new(0.55, 0.09, 0.68, 0.53)),
    ("Ease-in Cubic", BezierPoints::new(0.74, 0.12, 0.64, 0.29)),
    ("Ease-out Quadratic", BezierPoints::new(0.00, 0.00, 0.41, 0.96)),
    ("Ease-out Cubic", BezierPoints::new(0.08, 0.22, 0.22, 0.91)),
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StickReach {
    pub enabled: bool,
    /// Percent, clockwise from up, one point every 22.5 degrees.
    pub gains: [f32; 16],
}

impl Default for StickReach {
    fn default() -> Self {
        StickReach { enabled: false, gains: [100.0; 16] }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StickDeadzone {
    pub shape: DeadzoneShape,
    /// Percent of full deflection, for radial and axial.
    pub size: u8,
    pub curve: CurveDeadzone,
    pub reach: StickReach,
}

impl Default for StickDeadzone {
    fn default() -> Self {
        StickDeadzone {
            shape: DeadzoneShape::Radial,
            size: 8,
            curve: CurveDeadzone::default(),
            reach: StickReach::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VirtualOutput {
    pub kind: VirtualKind,
    /// Hide the physical controller from games while the virtual one is up.
    pub hide_physical: bool,
    /// Game rumble drives the controller (as haptics over Bluetooth).
    pub game_rumble: bool,
    /// Adaptive-trigger effects the game sends to the virtual DualSense.
    pub game_triggers: bool,
    /// Strength of the game's L2 and R2 effects in percent, 0..=100
    /// (issue 66); 100 passes them through untouched and isn't saved.
    #[serde(skip_serializing_if = "is_full_strength")]
    pub left_game_trigger_strength: u8,
    #[serde(skip_serializing_if = "is_full_strength")]
    pub right_game_trigger_strength: u8,
    /// Lightbar, player, and mute LEDs the game sends.
    pub game_leds: bool,
    /// Game haptics: the virtual DualSense's actuator channels.
    pub game_haptics: bool,
    /// Percent, 0..=200; past 100 a limiter holds the peaks.
    pub game_haptics_level: u8,
    /// Game speaker: the virtual DualSense's speaker channels, to the
    /// controller speaker over Bluetooth.
    pub game_speaker: bool,
    /// Percent, 0..=200; past 100 a limiter holds the peaks.
    pub game_speaker_level: u8,
    pub left_deadzone: StickDeadzone,
    pub right_deadzone: StickDeadzone,
    /// Invert left X, left Y, right X, right Y.
    pub invert: [bool; 4],
    /// Trigger range in percent, (start, end); below start reads 0, above end full.
    pub left_trigger_range: [u8; 2],
    pub right_trigger_range: [u8; 2],
    /// Pass touch points to the virtual DualSense even in touchpad-mouse mode.
    pub touch_passthrough: bool,
}

fn is_full_strength(v: &u8) -> bool {
    *v == 100
}

impl Default for VirtualOutput {
    fn default() -> Self {
        VirtualOutput {
            kind: VirtualKind::Off,
            hide_physical: true,
            game_rumble: true,
            game_triggers: true,
            left_game_trigger_strength: 100,
            right_game_trigger_strength: 100,
            game_leds: false,
            game_haptics: true,
            game_haptics_level: 100,
            game_speaker: true,
            // Past 100 % the limiter holds the peaks, so quiet speaker
            // sounds get louder and loud ones don't clip.
            game_speaker_level: 150,
            left_deadzone: StickDeadzone::default(),
            right_deadzone: StickDeadzone::default(),
            invert: [false; 4],
            left_trigger_range: [0, 100],
            right_trigger_range: [0, 100],
            touch_passthrough: true,
        }
    }
}

// ---------------------------------------------------------------- profile

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    pub name: String,
    pub lighting: Lighting,
    pub triggers: Triggers,
    pub rumble: Rumble,
    pub haptics: Haptics,
    pub microphone: Microphone,
    pub touchpad: Touchpad,
    pub gyro: Gyro,
    pub sticks: Sticks,
    pub mappings: Vec<Mapping>,
    #[serde(rename = "virtual")]
    pub virtual_out: VirtualOutput,
}

impl Default for Profile {
    fn default() -> Self {
        Profile {
            name: "Default".into(),
            lighting: Lighting::default(),
            triggers: Triggers::default(),
            rumble: Rumble::default(),
            haptics: Haptics::default(),
            microphone: Microphone::default(),
            touchpad: Touchpad::default(),
            gyro: Gyro::default(),
            sticks: Sticks::default(),
            mappings: Vec::new(),
            virtual_out: VirtualOutput::default(),
        }
    }
}

impl Profile {
    pub fn named(name: &str) -> Profile {
        Profile {
            name: name.to_string(),
            ..Default::default()
        }
    }

    /// The profiles a fresh install starts with, from `defaults/`: "Xbox"
    /// (a virtual Xbox 360 pad, touchpad as mouse) and "DualSense" (a
    /// virtual DualSense with game haptics, PS opens the Game Bar). A long
    /// press on Mute switches between them.
    pub fn starter_set() -> Vec<Profile> {
        [
            include_str!("../defaults/Xbox.json"),
            include_str!("../defaults/DualSense.json"),
        ]
        .iter()
        .map(|t| serde_json::from_str(t).expect("shipped default profile"))
        .collect()
    }
}

// ---------------------------------------------------------------- store

pub fn sanitize_file_name(name: &str) -> String {
    let mut s: String = name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    while s.ends_with('.') || s.ends_with(' ') {
        s.pop();
    }
    if s.is_empty() {
        s = "profile".into();
    }
    s
}

pub struct ProfileStore {
    list: RwLock<Vec<Arc<Profile>>>,
    rev: AtomicU64,
    dir: PathBuf,
    dirty: Mutex<HashSet<String>>,
    removed: Mutex<Vec<String>>,
}

impl ProfileStore {
    pub fn load(dir: &Path) -> ProfileStore {
        let _ = std::fs::create_dir_all(dir);
        let mut list: Vec<Arc<Profile>> = Vec::new();
        if let Ok(rd) = std::fs::read_dir(dir) {
            let mut paths: Vec<PathBuf> = rd
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.extension().map(|e| e == "json").unwrap_or(false))
                .collect();
            paths.sort();
            for p in paths {
                match std::fs::read_to_string(&p).map(|t| {
                    serde_json::from_str::<Profile>(t.trim_start_matches(crate::settings::BOM))
                }) {
                    Ok(Ok(mut prof)) => {
                        if prof.name.trim().is_empty() {
                            prof.name = p
                                .file_stem()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .into_owned();
                        }
                        if !list.iter().any(|q| q.name.eq_ignore_ascii_case(&prof.name)) {
                            list.push(Arc::new(prof));
                        }
                    }
                    Ok(Err(e)) => log::warn!("profile {} did not parse: {e}", p.display()),
                    Err(e) => log::warn!("profile {} unreadable: {e}", p.display()),
                }
            }
        }
        let store = ProfileStore {
            list: RwLock::new(list),
            rev: AtomicU64::new(1),
            dir: dir.to_path_buf(),
            dirty: Mutex::new(HashSet::new()),
            removed: Mutex::new(Vec::new()),
        };
        if store.list.read().is_empty() {
            for p in Profile::starter_set() {
                store.dirty.lock().insert(p.name.clone());
                store.list.write().push(Arc::new(p));
            }
            store.flush();
        }
        store
    }

    pub fn revision(&self) -> u64 {
        self.rev.load(Ordering::Acquire)
    }

    fn bump(&self) {
        self.rev.fetch_add(1, Ordering::AcqRel);
    }

    pub fn names(&self) -> Vec<String> {
        self.list.read().iter().map(|p| p.name.clone()).collect()
    }

    /// The profile to make the default when the default is gone (renamed
    /// away, deleted, or missing from a backup): "Xbox" while there is one,
    /// as on a fresh install, else the first. The list is sorted by name,
    /// so the first is often "DualSense".
    pub fn fallback_name(&self) -> String {
        let l = self.list.read();
        l.iter()
            .find(|p| p.name.eq_ignore_ascii_case(crate::settings::DEFAULT_PROFILE))
            .or_else(|| l.first())
            .map(|p| p.name.clone())
            .unwrap_or_default()
    }

    pub fn all(&self) -> Vec<Arc<Profile>> {
        self.list.read().clone()
    }

    pub fn find(&self, name: &str) -> Option<Arc<Profile>> {
        self.list.read().iter().find(|p| p.name == name).cloned()
    }

    /// The named profile (an exact match first, then ignoring case, the
    /// same rule as [`exists`](Self::exists)), or the first one.
    pub fn get_or_first(&self, name: &str) -> Arc<Profile> {
        let l = self.list.read();
        l.iter()
            .find(|p| p.name == name)
            .or_else(|| l.iter().find(|p| p.name.eq_ignore_ascii_case(name)))
            .or_else(|| l.first())
            .cloned()
            .unwrap_or_else(|| Arc::new(Profile::default()))
    }

    pub fn exists(&self, name: &str) -> bool {
        self.list
            .read()
            .iter()
            .any(|p| p.name.eq_ignore_ascii_case(name))
    }

    /// Replace a profile by name (the name inside `p` must already exist).
    pub fn update(&self, p: Profile) {
        let mut l = self.list.write();
        if let Some(slot) = l.iter_mut().find(|q| q.name == p.name) {
            if **slot == p {
                return;
            }
            self.dirty.lock().insert(p.name.clone());
            *slot = Arc::new(p);
            drop(l);
            self.bump();
        }
    }

    pub fn unique_name(&self, base: &str) -> String {
        let base = base.trim();
        let base = if base.is_empty() { "Profile" } else { base };
        if !self.exists(base) {
            return base.to_string();
        }
        for n in 1.. {
            let cand = format!("{base} ({n})");
            if !self.exists(&cand) {
                return cand;
            }
        }
        unreachable!()
    }

    pub fn add(&self, mut p: Profile) -> String {
        p.name = self.unique_name(&p.name);
        let name = p.name.clone();
        self.dirty.lock().insert(name.clone());
        self.list.write().push(Arc::new(p));
        self.bump();
        name
    }

    pub fn duplicate(&self, name: &str) -> Option<String> {
        let src = self.find(name)?;
        let mut p = (*src).clone();
        p.name = format!("{} copy", src.name);
        Some(self.add(p))
    }

    pub fn rename(&self, old: &str, new: &str) -> Result<(), String> {
        let new = new.trim();
        if new.is_empty() {
            return Err("Name can't be empty".into());
        }
        if new.len() > 64 {
            return Err("Name is too long".into());
        }
        if !new.eq_ignore_ascii_case(old) && self.exists(new) {
            return Err("A profile with that name already exists".into());
        }
        let mut l = self.list.write();
        let Some(slot) = l.iter_mut().find(|q| q.name == old) else {
            return Err("Profile not found".into());
        };
        let mut p = (**slot).clone();
        p.name = new.to_string();
        *slot = Arc::new(p);
        drop(l);
        self.removed.lock().push(old.to_string());
        self.dirty.lock().insert(new.to_string());
        self.bump();
        Ok(())
    }

    pub fn delete(&self, name: &str) -> bool {
        let mut l = self.list.write();
        if l.len() <= 1 {
            return false;
        }
        let before = l.len();
        l.retain(|p| p.name != name);
        let removed = l.len() != before;
        drop(l);
        if removed {
            self.removed.lock().push(name.to_string());
            self.bump();
        }
        removed
    }

    /// Replace every profile (a restore). Files of profiles that are gone
    /// are removed at the next flush.
    pub fn replace_all(&self, profiles: Vec<Profile>) {
        let mut l = self.list.write();
        let old: Vec<String> = l.iter().map(|p| p.name.clone()).collect();
        *l = profiles.into_iter().map(Arc::new).collect();
        let mut dirty = self.dirty.lock();
        dirty.clear();
        dirty.extend(l.iter().map(|p| p.name.clone()));
        drop(dirty);
        drop(l);
        self.removed.lock().extend(old);
        self.bump();
    }

    pub fn import(&self, path: &Path) -> Result<String, String> {
        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        let mut p: Profile = serde_json::from_str(text.trim_start_matches(crate::settings::BOM))
            .map_err(|e| crate::localized_format!("Not a profile: {e}", "Não é um perfil: {e}", "No es un perfil: {e}", "不是配置文件：{e}"))?;
        if p.name.trim().is_empty() {
            p.name = path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
        }
        Ok(self.add(p))
    }

    pub fn export(&self, name: &str, path: &Path) -> Result<(), String> {
        let p = self.find(name).ok_or("Profile not found")?;
        let text = serde_json::to_string_pretty(&*p).map_err(|e| e.to_string())?;
        std::fs::write(path, text).map_err(|e| e.to_string())
    }

    fn file_for(&self, name: &str) -> PathBuf {
        self.dir.join(format!("{}.json", sanitize_file_name(name)))
    }

    /// Write dirty profiles and remove deleted files. Writes go through a
    /// temp file and a rename so a crash never leaves half a profile.
    pub fn flush(&self) {
        let removed: Vec<String> = std::mem::take(&mut *self.removed.lock());
        for name in removed {
            if !self.exists(&name) {
                let _ = std::fs::remove_file(self.file_for(&name));
            }
        }
        let dirty: Vec<String> = self.dirty.lock().drain().collect();
        for name in dirty {
            let Some(p) = self.find(&name) else { continue };
            let path = self.file_for(&name);
            let tmp = path.with_extension("json.tmp");
            match serde_json::to_string_pretty(&*p) {
                Ok(text) => {
                    if std::fs::write(&tmp, text).is_ok() {
                        if let Err(e) = std::fs::rename(&tmp, &path) {
                            log::warn!("saving profile {name}: {e}");
                        }
                    }
                }
                Err(e) => log::warn!("serializing profile {name}: {e}"),
            }
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        for p in Profile::starter_set() {
            let s = serde_json::to_string(&p).unwrap();
            let q: Profile = serde_json::from_str(&s).unwrap();
            assert_eq!(p, q);
        }
    }

    #[test]
    fn trigger_conditions_are_off_and_left_out_until_turned_on() {
        let p: Profile = serde_json::from_str(
            r#"{"name":"Old","triggers":{"left":{"type":"off"},"right":{"type":"feedback","position":2,"strength":5}}}"#,
        )
        .unwrap();
        assert!(!p.triggers.left_needs_r2 && !p.triggers.right_needs_l2);
        assert_eq!(p.triggers.hold_at, DEFAULT_HOLD_AT);
        assert_eq!(
            p.triggers.right,
            TriggerEffect::Feedback {
                position: 2,
                strength: 5
            }
        );
        for p in Profile::starter_set() {
            assert!(!p.triggers.left_needs_r2 && !p.triggers.right_needs_l2, "{}", p.name);
            let json = serde_json::to_string(&p).unwrap();
            for field in ["left_needs_r2", "right_needs_l2", "hold_at"] {
                assert!(!json.contains(field), "{} {field}", p.name);
            }
        }
        let mut on = Profile::default();
        on.triggers.right_needs_l2 = true;
        on.triggers.hold_at = 25;
        let json = serde_json::to_string(&on).unwrap();
        assert!(json.contains(r#""right_needs_l2":true"#) && json.contains(r#""hold_at":25"#));
        assert_eq!(serde_json::from_str::<Profile>(&json).unwrap(), on);
    }

    #[test]
    fn game_trigger_strength_is_full_and_left_out_until_changed() {
        let p: Profile =
            serde_json::from_str(r#"{"name":"Old","virtual":{"kind":"DualSense","game_triggers":true}}"#).unwrap();
        assert_eq!(p.virtual_out.left_game_trigger_strength, 100);
        assert_eq!(p.virtual_out.right_game_trigger_strength, 100);
        for p in Profile::starter_set() {
            assert_eq!(p.virtual_out.left_game_trigger_strength, 100, "{}", p.name);
            assert_eq!(p.virtual_out.right_game_trigger_strength, 100, "{}", p.name);
            let json = serde_json::to_string(&p).unwrap();
            assert!(!json.contains("game_trigger_strength"), "{}", p.name);
        }
        let mut on = Profile::default();
        on.virtual_out.right_game_trigger_strength = 60;
        let json = serde_json::to_string(&on).unwrap();
        assert!(json.contains(r#""right_game_trigger_strength":60"#));
        assert!(!json.contains("left_game_trigger_strength"));
        assert_eq!(serde_json::from_str::<Profile>(&json).unwrap(), on);
    }

    #[test]
    fn classic_rumble_always_is_off_and_left_out_until_turned_on() {
        let p: Profile =
            serde_json::from_str(r#"{"name":"Old","rumble":{"power_reduction":2,"enhanced":false}}"#).unwrap();
        assert!(!p.rumble.always_classic);
        assert_eq!(p.rumble.power_reduction, 2);
        for p in Profile::starter_set() {
            assert!(!p.rumble.always_classic, "{}", p.name);
            let json = serde_json::to_string(&p).unwrap();
            assert!(!json.contains("always_classic"), "{}", p.name);
        }
        let mut on = Profile::default();
        on.rumble.always_classic = true;
        let json = serde_json::to_string(&on).unwrap();
        assert!(json.contains(r#""always_classic":true"#));
        assert_eq!(serde_json::from_str::<Profile>(&json).unwrap(), on);
    }

    #[test]
    fn older_mappings_load_without_turbo_variation() {
        let m: Mapping = serde_json::from_str(r#"{"button":"Cross","mode":"Turbo","turbo_ms":120}"#).unwrap();
        assert_eq!((m.mode, m.turbo_ms, m.turbo_variation_ms), (HoldStyle::Turbo, 120, 0));
        assert_eq!(Mapping::default().turbo_variation_ms, 0);
        for p in Profile::starter_set() {
            assert!(p.mappings.iter().all(|m| m.turbo_variation_ms == 0), "{}", p.name);
        }
    }

    #[test]
    fn older_profiles_load_with_dualshock4_audio_off() {
        let p: Profile =
            serde_json::from_str(r#"{"name":"Old","haptics":{"speaker_volume":50,"pc_audio_on_speaker":true}}"#)
                .unwrap();
        assert_eq!(p.haptics.ds4_audio, Ds4Audio::default());
        assert!(!p.haptics.ds4_audio.pc_audio && !p.haptics.ds4_audio.game_speaker);
        for p in Profile::starter_set() {
            assert_eq!(p.haptics.ds4_audio, Ds4Audio::default(), "{}", p.name);
        }
    }

    #[test]
    fn replace_all_swaps_profiles_and_their_files() {
        let dir = std::env::temp_dir().join(format!("dsz-replace-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = ProfileStore::load(&dir);
        assert_eq!(store.names(), ["Xbox", "DualSense"]);
        let rev = store.revision();
        store.replace_all(vec![Profile::named("Racing"), Profile::named("xbox")]);
        assert_eq!(store.names(), ["Racing", "xbox"]);
        assert!(store.revision() > rev);
        store.flush();
        let mut files: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().to_lowercase())
            .collect();
        files.sort();
        // "Xbox" and "xbox" are one file on Windows; DualSense is gone.
        assert_eq!(files, ["racing.json", "xbox.json"]);
        let again = ProfileStore::load(&dir);
        assert_eq!(again.names(), ["Racing", "xbox"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_default_falls_back_to_xbox_not_the_first_name() {
        let dir = std::env::temp_dir().join(format!("dsz-fallback-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = ProfileStore::load(&dir);
        store.replace_all(vec![Profile::named("DualSense"), Profile::named("Racing"), Profile::named("Xbox")]);
        assert_eq!(store.fallback_name(), "Xbox");
        store.replace_all(vec![Profile::named("DualSense"), Profile::named("xbox")]);
        assert_eq!(store.fallback_name(), "xbox", "the stored spelling");
        store.replace_all(vec![Profile::named("DualSense"), Profile::named("Racing")]);
        assert_eq!(store.fallback_name(), "DualSense", "no Xbox: the first");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn shipped_defaults() {
        let set = Profile::starter_set();
        let names: Vec<&str> = set.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Xbox", "DualSense"]);
        assert_eq!(set[0].virtual_out.kind, VirtualKind::Xbox360);
        assert_eq!(set[0].touchpad.mode, TouchMode::Mouse);
        assert_eq!(set[1].virtual_out.kind, VirtualKind::DualSense);
        // PS presses the Xbox button and still reaches the game's pad, so
        // other apps that read it (an overlay's open button) see it too.
        assert!(set[1].mappings.iter().any(|m| m.button == Button::Ps
            && !m.mute
            && m.action == Action::Xbox { button: XboxPadButton::Guide }));
        // The files hold only what differs from the defaults; the rest is
        // filled in from them.
        for p in &set {
            assert!(p
                .mappings
                .iter()
                .any(|m| m.button == Button::Mute && m.gesture == Gesture::LongPress));
            assert_eq!(p.virtual_out.left_deadzone, StickDeadzone::default());
            assert_eq!(p.gyro, Gyro::default());
        }
        let d = crate::settings::Settings::default();
        assert_eq!(d.default_profile, "Xbox");
        assert_eq!(d.dualsense_profile, "DualSense");
        assert_eq!(d.fallback_pad, crate::settings::FallbackPad::Off);
    }

    #[test]
    fn louder_speaker_defaults() {
        let p = Profile::default();
        assert_eq!(p.haptics.speaker_volume, 100);
        assert_eq!(p.haptics.speaker_amp, SpeakerAmp::Louder);
        assert_eq!(p.haptics.speaker_amp.preamp(), 3);
        assert_eq!(SpeakerAmp::Normal.preamp(), 0x02, "Normal is what Linux sends");
        assert_eq!((p.virtual_out.game_haptics_level, p.virtual_out.game_speaker_level), (100, 150));
        // A profile from before the amplifier setting gets Louder; its saved
        // volume and levels are kept as they are.
        let h: Haptics = serde_json::from_str(r#"{"speaker_volume":60}"#).unwrap();
        assert_eq!(h.speaker_amp, SpeakerAmp::Louder);
        assert_eq!(h.speaker_volume, 60);
        let v: VirtualOutput = serde_json::from_str(r#"{"game_speaker_level":100}"#).unwrap();
        assert_eq!(v.game_speaker_level, 100);
        let mut h = Haptics::default();
        h.speaker_amp = SpeakerAmp::Loudest;
        let back: Haptics = serde_json::from_str(&serde_json::to_string(&h).unwrap()).unwrap();
        assert_eq!(back.speaker_amp, SpeakerAmp::Loudest);
        let v: VirtualOutput = serde_json::from_str(r#"{"game_haptics_level":180}"#).unwrap();
        assert_eq!(v.game_haptics_level, 180);
    }

    #[test]
    fn gyro_from_before_right_stick_loads_unchanged() {
        let g: Gyro = serde_json::from_str(r#"{"mode":"Mouse","sensitivity":20.0}"#).unwrap();
        assert_eq!(g.mode, GyroMode::Mouse);
        assert_eq!(g.sensitivity, 20.0);
        assert_eq!((g.stick_speed, g.stick_min, g.stick_curve), (120.0, 0.0, 1.0));
        assert_eq!(Gyro::default().mode, GyroMode::Off);
        let mut g = Gyro::default();
        g.mode = GyroMode::RightStick;
        let back: Gyro = serde_json::from_str(&serde_json::to_string(&g).unwrap()).unwrap();
        assert_eq!(back, g);
    }

    #[test]
    fn partial_file_loads() {
        let p: Profile =
            serde_json::from_str(r#"{"name":"x","lighting":{"brightness":5}}"#).unwrap();
        assert_eq!(p.name, "x");
        assert_eq!(p.lighting.brightness, 5);
        assert_eq!(p.lighting.mode, LightMode::Static);
        assert_eq!(p.lighting.audio_quiet, default_audio_quiet());
        assert_eq!(p.lighting.audio_medium, default_audio_medium());
        assert_eq!(p.lighting.audio_loud, default_audio_loud());
        assert_eq!(p.lighting.audio_medium_at, default_audio_medium_at());
        assert_eq!(p.lighting.audio_loud_at, default_audio_loud_at());
        assert!(!p.lighting.battery_fade, "old profiles keep their color");
        // Existing profiles never start recording after this upgrade.
        assert!(!p.microphone.enabled);
        assert_eq!(p.microphone.gain_percent, 100);
        assert_eq!(p.microphone.source, MicrophoneSource::Auto);
        assert_eq!(p.virtual_out.left_deadzone.reach, StickReach::default());
        assert_eq!(p.virtual_out.right_deadzone.reach, StickReach::default());
    }

    #[test]
    fn stick_reach_defaults_and_round_trips() {
        let old: StickDeadzone = serde_json::from_str(r#"{"shape":"Curve","size":12,"curve":{"outer":91.0}}"#).unwrap();
        assert_eq!(old.shape, DeadzoneShape::Curve);
        assert_eq!(old.curve.outer, 91.0);
        assert_eq!(old.reach, StickReach::default());
        let mut p = Profile::default();
        p.virtual_out.left_deadzone.reach.enabled = true;
        p.virtual_out.left_deadzone.reach.gains[8] = 116.0;
        p.virtual_out.right_deadzone.reach.gains[0] = 75.5;
        let q: Profile = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        assert_eq!(p, q);
    }

    #[test]
    fn bezier_curves_default_off_and_round_trip() {
        // Curve settings saved before Bezier curves keep the response slider.
        let old: StickDeadzone =
            serde_json::from_str(r#"{"shape":"Curve","curve":{"inner":10.0,"response":-2.5}}"#).unwrap();
        assert_eq!(old.curve.kind, CurveKind::Response);
        assert_eq!(old.curve.response, -2.5);
        assert_eq!(old.curve.slot, 0);
        let mut p = Profile::default();
        let c = &mut p.virtual_out.right_deadzone.curve;
        c.kind = CurveKind::Bezier;
        c.bezier = BezierPoints::new(0.25, 0.15, 0.7, 0.6);
        c.custom[2] = BezierPoints::new(0.1, 0.2, 0.3, 0.4);
        c.slot = 3;
        let q: Profile = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        assert_eq!(p, q);
        let partial: BezierPoints = serde_json::from_str(r#"{"x1":0.5}"#).unwrap();
        assert_eq!(partial, BezierPoints { x1: 0.5, ..BezierPoints::GLIDE });
        assert_eq!(BezierPoints::new(f32::NAN, -1.0, 2.0, 0.5).clamped(), BezierPoints::new(0.0, 0.0, 1.0, 0.5));
    }

    #[test]
    fn microphone_settings_round_trip() {
        let p: Profile = serde_json::from_str(
            r#"{"microphone":{"enabled":true,"muted":true,"source":"Headset","gain_percent":150,"mute_button":false}}"#,
        ).unwrap();
        assert!(p.microphone.enabled && p.microphone.muted);
        assert_eq!(p.microphone.source, MicrophoneSource::Headset);
        assert_eq!(p.microphone.gain_percent, 150);
        assert!(!p.microphone.mute_button);
        let q: Profile = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        assert_eq!(p, q);
    }

    #[test]
    fn file_names() {
        assert_eq!(sanitize_file_name("a/b:c. "), "a_b_c");
        assert_eq!(sanitize_file_name("..."), "profile");
    }

    #[test]
    fn turn_off_action_round_trips() {
        let m = Mapping {
            button: Button::Ps,
            with: vec![Button::L1, Button::R1],
            gesture: Gesture::LongPress,
            action: Action::TurnOffController,
            ..Mapping::default()
        };
        let s = serde_json::to_string(&m).unwrap();
        assert!(s.contains("\"kind\":\"turn_off_controller\""));
        let back: Mapping = serde_json::from_str(&s).unwrap();
        assert_eq!(back, m);
        assert!(back.is_combo());
        // A profile file that only sets the action still loads it.
        let p: Profile = serde_json::from_str(
            r#"{"name":"off","mappings":[{"action":{"kind":"turn_off_controller"}}]}"#,
        )
        .unwrap();
        assert_eq!(p.mappings[0].action, Action::TurnOffController);
        assert_eq!(p.mappings[0].button, Button::Cross);
    }

    #[test]
    fn gyro_enable_action_round_trips_and_old_profiles_load_unchanged() {
        let a = Action::ToggleGyroEnabled;
        let j = serde_json::to_string(&a).unwrap();
        assert_eq!(j, r#"{"kind":"toggle_gyro_enabled"}"#);
        assert_eq!(serde_json::from_str::<Action>(&j).unwrap(), a);
        // A profile saved before it, with Toggle gyro, loads and saves as it did.
        let old = r#"{"name":"old","gyro":{"mode":"Mouse","activation":{"WhileHeld":"L2"}},"mappings":[{"button":"Triangle","action":{"kind":"toggle_gyro_mouse"}}]}"#;
        let p: Profile = serde_json::from_str(old).unwrap();
        assert_eq!(p.mappings[0].action, Action::ToggleGyroMouse);
        assert_eq!(p.gyro.activation, GyroActivation::WhileHeld(Button::L2));
        let saved = serde_json::to_string(&p).unwrap();
        assert!(!saved.contains("toggle_gyro_enabled"));
        assert!(saved.contains(r#""kind":"toggle_gyro_mouse""#));
        assert_eq!(serde_json::from_str::<Profile>(&saved).unwrap(), p);
        let d = serde_json::to_string(&Profile::default()).unwrap();
        assert!(!d.contains("toggle_gyro_enabled"));
    }

    #[test]
    fn text_action_round_trips() {
        let a = Action::Text { text: "Hi there!".into() };
        let j = serde_json::to_string(&a).unwrap();
        assert_eq!(j, r#"{"kind":"text","text":"Hi there!"}"#);
        assert_eq!(serde_json::from_str::<Action>(&j).unwrap(), a);
    }

    #[test]
    fn hold_profile_action_round_trips() {
        let a = Action::HoldProfile {
            name: "Chord".into(),
            then: String::new(),
            press: false,
        };
        let j = serde_json::to_string(&a).unwrap();
        assert_eq!(j, r#"{"kind":"hold_profile","name":"Chord","then":""}"#);
        assert_eq!(serde_json::from_str::<Action>(&j).unwrap(), a);
        // Without a release profile it goes back.
        let b: Action = serde_json::from_str(r#"{"kind":"hold_profile","name":"Chord"}"#).unwrap();
        assert_eq!(b, a);
        // Pressing the button in the held profile too is saved only when on.
        let c = Action::HoldProfile {
            name: "Chord".into(),
            then: String::new(),
            press: true,
        };
        let j = serde_json::to_string(&c).unwrap();
        assert_eq!(j, r#"{"kind":"hold_profile","name":"Chord","then":"","press":true}"#);
        assert_eq!(serde_json::from_str::<Action>(&j).unwrap(), c);
    }

    #[test]
    fn touchpad_mapping_still_loads() {
        // A profile saved before zone clicks existed.
        let p: Profile = serde_json::from_str(
            r#"{"name":"old","mappings":[{"button":"Touchpad","mute":true,"action":{"kind":"mouse","button":"Right"}}]}"#,
        )
        .unwrap();
        assert_eq!(p.mappings.len(), 1);
        assert_eq!(p.mappings[0].button, Button::Touchpad);
        assert!(p.mappings[0].mute);
        assert_eq!(
            p.mappings[0].action,
            Action::Mouse {
                button: MouseButton::Right
            }
        );
        assert_eq!(p.touchpad, Touchpad::default());

        let mut q = Profile::named("zones");
        for b in [
            Button::TouchpadLeft,
            Button::TouchpadCenter,
            Button::TouchpadRight,
        ] {
            q.mappings.push(Mapping {
                button: b,
                ..Default::default()
            });
        }
        let again: Profile = serde_json::from_str(&serde_json::to_string(&q).unwrap()).unwrap();
        assert_eq!(again, q);
    }
}
