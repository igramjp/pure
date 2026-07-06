use midir::{MidiInput, MidiInputConnection, MidiInputPort};
use oshiki::{get_frequency, get_note_name, note_to_index, Temperament};
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

fn main() {
    // Die quietly on SIGPIPE (e.g. `oshiki | head`) instead of panicking,
    // matching normal Unix CLI behavior.
    #[cfg(unix)]
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }

    let mut args: Vec<String> = std::env::args().collect();

    // --- Argument Parsing ---
    // Flags can appear anywhere; extract them before positional parsing.
    let root_anchor = args.iter().any(|a| a == "--root-anchor");
    args.retain(|a| a != "--root-anchor");

    let mut temperament = Temperament::Sanbun;
    let mut temperament_flag_count = 0;
    args.retain(|a| {
        let t = match a.as_str() {
            "--sanbun" => Some(Temperament::Sanbun),
            "--just" => Some(Temperament::Just),
            "--equal" => Some(Temperament::Equal),
            _ => None,
        };
        match t {
            Some(t) => {
                temperament = t;
                temperament_flag_count += 1;
                false
            }
            None => true,
        }
    });
    if temperament_flag_count > 1 {
        eprintln!("Error: Specify at most one of --sanbun, --just, --equal.");
        return;
    }

    let mut device_id: Option<usize> = None;
    let mut root_key_str = "D"; // Ichikotsu (壱越), the traditional fundamental
    let mut reference_frequency: f32 = 430.0;
    let mut show_usage = false;

    if args.len() > 1 && (args[1] == "list" || args[1] == "--help" || args[1] == "-h") {
        show_usage = true;
    } else if args.len() == 1 {
        // No args, default behavior is to print table for C @ 440Hz
    } else {
        // Try to parse first arg as device ID
        match args[1].parse::<usize>() {
            Ok(id) => {
                // First arg is a valid device ID
                device_id = Some(id);
                if args.len() > 2 {
                    root_key_str = &args[2];
                }
                if args.len() > 3 {
                    reference_frequency = match args[3].parse() {
                        Ok(freq) => freq,
                        Err(_) => {
                            eprintln!("Error: Invalid reference frequency '{}'. Expected a number (e.g., 440.0).", args[3]);
                            return;
                        }
                    };
                }
            }
            Err(_) => {
                // First arg is not a number, treat it as a root key.
                // Device ID is None, so we'll just print the table.
                root_key_str = &args[1];
                if args.len() > 2 {
                    reference_frequency = match args[2].parse() {
                        Ok(freq) => freq,
                        Err(_) => {
                            eprintln!("Error: Invalid reference frequency '{}'. Expected a number (e.g., 440.0).", args[2]);
                            return;
                        }
                    };
                }
            }
        }
    }

    if show_usage {
        println!("Usage: oshiki <device_id> [root_key] [reference_frequency] [options]");
        println!("       oshiki [root_key] [reference_frequency] [options]");
        println!("       oshiki list");
        println!("\nArguments:");
        println!("  <device_id>            : The ID of the MIDI device to use for live frequency display.");
        println!("  [root_key]             : The root key of the scale (e.g., C, G, A#). Default: D (Ichikotsu).");
        println!("  [reference_frequency]  : The reference frequency for A4. Default: 430.0 (Oshiki, the gagaku pitch).");
        println!("  list                   : Shows this help message and available MIDI devices.");
        println!("\nTemperament options (at most one):");
        println!("  --sanbun               : Sanbun-Soneki (三分損益法), the traditional chain-of-fifths");
        println!("                           derivation of the Japanese twelve ritsu. (default)");
        println!("  --just                 : 5-limit Just Intonation.");
        println!("  --equal                : 12-tone Equal Temperament (root_key is ignored).");
        println!("\nOther options:");
        println!("  --root-anchor          : Anchor the root note to its Equal Temperament pitch instead of");
        println!("                           anchoring A4 to the reference frequency. Matches how most synth");
        println!("                           microtuning presets behave (root = 0 cents deviation).");
        println!("\nIf <device_id> is omitted, the program will print a full frequency table.");
        println!("\nAvailable MIDI devices:");

        let midi_in = MidiInput::new("MIDI Input").expect("Failed to create MIDI input");
        let in_ports = midi_in.ports();

        if in_ports.is_empty() {
            println!("  No MIDI devices found.");
        } else {
            for (i, port) in in_ports.iter().enumerate() {
                let port_name = midi_in
                    .port_name(port)
                    .unwrap_or_else(|_| "Unknown".to_string());
                println!("  {}: {}", i, port_name);
            }
        }
        return;
    }


    // --- Just Intonation Setup ---

    let root_index = match note_to_index(root_key_str) {
        Some(index) => index,
        None => {
            eprintln!("Error: Invalid root key '{}'. Use one of C, C#, Db, D, etc.", root_key_str);
            return;
        }
    };
    
    // --- Main Logic: Table or MIDI input ---
    if let Some(id) = device_id {
        // --- Live MIDI Input Mode ---
        let midi_in = MidiInput::new("MIDI Input").expect("Failed to create MIDI input");
        let in_ports = midi_in.ports();

        if in_ports.is_empty() {
            eprintln!("Error: No MIDI devices found.");
            return;
        }
        if id >= in_ports.len() {
            eprintln!("Error: Invalid device ID: {}. Available devices are 0 to {}.", id, in_ports.len() - 1);
            return;
        }

        let in_port = &in_ports[id];
        let port_name = midi_in
            .port_name(in_port)
            .unwrap_or_else(|_| "Unknown".to_string());

        let settings = settings_label(temperament, root_key_str, reference_frequency, root_anchor);
        println!("\nConnected to: {}. {}", port_name, settings);
        println!("Waiting for MIDI input...");

        println!("\n{:<12} {:<12} {:<15}", "MIDI Note", "Name", "Frequency (Hz)");
        println!("{}", "-".repeat(41));

        let (tx, rx): (std::sync::mpsc::Sender<u8>, Receiver<u8>) = channel();
        let _conn_in = connect_midi_in(midi_in, in_port.clone(), tx);

        loop {
            // Only check for messages, don't block forever
            if let Ok(note) = rx.try_recv() {
                let final_frequency = get_frequency(note, root_index, reference_frequency, root_anchor, temperament);
                let note_name = get_note_name(note as i16);
                let octave = (note as i16 / 12) - 1;
                let full_name = format!("{}{}", note_name, octave);

                println!("{:<12} {:<12} {:<15.3}", note, full_name, final_frequency);
            }
            std::thread::sleep(Duration::from_millis(10)); // Prevent busy-waiting
        }
    } else {
        // --- Frequency Table Mode ---
        let settings = settings_label(temperament, root_key_str, reference_frequency, root_anchor);
        println!("\n--- Frequency Table ({}) ---", settings);
        println!("{:<12} {:<12} {:<15}", "MIDI Note", "Name", "Frequency (Hz)");
        println!("{}", "-".repeat(41));

        for midi_note in 0..=127 {
            let final_frequency = get_frequency(midi_note, root_index, reference_frequency, root_anchor, temperament);
            let note_name = get_note_name(midi_note as i16);
            let octave = (midi_note as i16 / 12) - 1;
            let full_name = format!("{}{}", note_name, octave);

            println!("{:<12} {:<12} {:<15.3}", midi_note, full_name, final_frequency);
        }
        println!("{}", "-".repeat(41));
    }
}

// --- Helper Functions ---

// Builds the settings summary shown in the table header / MIDI mode banner.
fn settings_label(
    temperament: Temperament,
    root_key_str: &str,
    reference_frequency: f32,
    root_anchor: bool,
) -> String {
    if temperament == Temperament::Equal {
        // Root and anchor are meaningless in Equal Temperament.
        format!("{}, A4: {:.2} Hz", temperament.name(), reference_frequency)
    } else {
        let anchor_label = if root_anchor { "Root (ET)" } else { "A4" };
        format!(
            "{}, Root: {}, A4 Reference: {:.2} Hz, Anchor: {}",
            temperament.name(), root_key_str, reference_frequency, anchor_label
        )
    }
}

// Creates the MIDI input connection and sends note-on messages to a channel.
fn connect_midi_in(
    midi_in: MidiInput,
    port: MidiInputPort,
    sender: std::sync::mpsc::Sender<u8>,
) -> MidiInputConnection<()> {
    midi_in
        .connect(
            &port,
            "midir-read-input",
            move |_, message, _| {
                // Check for Note On message (status 0x90) on any channel
                if message.len() >= 3 && message[0] & 0xF0 == 0x90 {
                    let note = message[1];
                    // Some controllers send Note On with velocity 0 instead of Note Off.
                    let velocity = message[2];
                    if velocity > 0 {
                        sender.send(note).unwrap();
                    }
                }
            },
            (),
        )
        .expect("Failed to connect to MIDI input")
}