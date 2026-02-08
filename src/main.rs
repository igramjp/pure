use midir::{MidiInput, MidiInputConnection, MidiInputPort};
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

// Ratios for the 12 chromatic intervals starting from the root note (Unison).
// These are standard 5-limit Just Intonation ratios.
const JUST_RATIOS: [f32; 12] = [
    1.0 / 1.0,      // Unison (I)
    16.0 / 15.0,    // Minor Second (m2)
    9.0 / 8.0,      // Major Second (M2)
    6.0 / 5.0,      // Minor Third (m3)
    5.0 / 4.0,      // Major Third (M3)
    4.0 / 3.0,      // Perfect Fourth (P4)
    45.0 / 32.0,    // Augmented Fourth / Tritone (A4)
    3.0 / 2.0,      // Perfect Fifth (P5)
    8.0 / 5.0,      // Minor Sixth (m6)
    5.0 / 3.0,      // Major Sixth (M6)
    9.0 / 5.0,      // Minor Seventh (m7)
    15.0 / 8.0,     // Major Seventh (M7)
];

fn main() {
    let args: Vec<String> = std::env::args().collect();

    // --- Argument Parsing ---
    let mut device_id: Option<usize> = None;
    let mut root_key_str = "C";
    let mut reference_frequency: f32 = 440.0;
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
                    reference_frequency = args[3].parse().unwrap_or(440.0);
                }
            }
            Err(_) => {
                // First arg is not a number, treat it as a root key.
                // Device ID is None, so we'll just print the table.
                root_key_str = &args[1];
                if args.len() > 2 {
                    reference_frequency = args[2].parse().unwrap_or(440.0);
                }
            }
        }
    }

    if show_usage {
        println!("Usage: pure <device_id> [root_key] [reference_frequency]");
        println!("       pure [root_key] [reference_frequency]");
        println!("       pure list");
        println!("\nArguments:");
        println!("  <device_id>            : The ID of the MIDI device to use for live frequency display.");
        println!("  [root_key]             : The root key for the Just Intonation scale (e.g., C, G, A#). Default: C.");
        println!("  [reference_frequency]  : The reference frequency for A4. Default: 440.0.");
        println!("  list                   : Shows this help message and available MIDI devices.");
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

        if id >= in_ports.len() {
            eprintln!("Error: Invalid device ID: {}. Available devices are 0 to {}.", id, in_ports.len() - 1);
            return;
        }

        let in_port = &in_ports[id];
        let port_name = midi_in
            .port_name(in_port)
            .unwrap_or_else(|_| "Unknown".to_string());

        println!("\nConnected to: {}. Root: {}, A4 Reference: {} Hz", port_name, root_key_str, reference_frequency);
        println!("Waiting for MIDI input...");

        println!("\n{:<12} {:<12} {:<15}", "MIDI Note", "Name", "Frequency (Hz)");
        println!("{}", "-".repeat(41));

        let (tx, rx): (std::sync::mpsc::Sender<u8>, Receiver<u8>) = channel();
        let _conn_in = connect_midi_in(midi_in, in_port.clone(), tx);

        loop {
            // Only check for messages, don't block forever
            if let Ok(note) = rx.try_recv() {
                let final_frequency = get_just_intonation_frequency(note, root_index, reference_frequency);
                let note_name = get_note_name(note as i16);
                let octave = (note as i16 / 12) - 1;
                let full_name = format!("{}{}", note_name, octave);

                println!("{:<12} {:<12} {:<15.3}", note, full_name, final_frequency);
            }
            std::thread::sleep(Duration::from_millis(10)); // Prevent busy-waiting
        }
    } else {
        // --- Frequency Table Mode ---
        println!("\n--- Just Intonation Frequency Table (Root: {}, A4 Reference: {:.2} Hz) ---", root_key_str, reference_frequency);
        println!("{:<12} {:<12} {:<15}", "MIDI Note", "Name", "Frequency (Hz)");
        println!("{}", "-".repeat(41));

        for midi_note in 0..=127 {
            let final_frequency = get_just_intonation_frequency(midi_note, root_index, reference_frequency);
            let note_name = get_note_name(midi_note as i16);
            let octave = (midi_note as i16 / 12) - 1;
            let full_name = format!("{}{}", note_name, octave);

            println!("{:<12} {:<12} {:<15.3}", midi_note, full_name, final_frequency);
        }
        println!("{}", "-".repeat(41));
    }
}

// --- Helper Functions ---

// Calculates the Just Intonation frequency for a given MIDI note.
fn get_just_intonation_frequency(midi_note: u8, root_index: usize, reference_frequency: f32) -> f32 {
    // The base frequency of A4 (MIDI note 69) is our reference_frequency.
    let a4_midi_note = 69.0;

    // Find the MIDI note number of the root note in the same octave as the input `midi_note`.
    let octave = (midi_note / 12) as i32;
    let root_midi_in_octave = octave * 12 + root_index as i32;

    // Calculate the Equal Temperament frequency of that root note.
    let root_freq_et = reference_frequency * (2.0f32).powf((root_midi_in_octave as f32 - a4_midi_note) / 12.0);

    // Find the interval (in semitones) between the input note and the octave's root note.
    let note_index_in_octave = (midi_note % 12) as usize;
    let interval = (note_index_in_octave + 12 - root_index) % 12;

    // Get the JI ratio for this interval.
    let ratio = JUST_RATIOS[interval];

    // The final frequency is the root's frequency multiplied by the interval's ratio.
    let mut final_freq = root_freq_et * ratio;
    
    // If the note is "before" the root in the scale (e.g., root is G, note is C),
    // its calculated interval places it in the correct scale degree, but its frequency
    // should be in the octave above the root.
    if note_index_in_octave < root_index {
        final_freq *= 2.0;
    }

    final_freq
}

// Converts a note name string (e.g., "C#") to a MIDI index (C=0, C#=1, ... B=11).
fn note_to_index(note: &str) -> Option<usize> {
    let upper = note.to_uppercase();
    match upper.as_str() {
        "C" | "B#" => Some(0),
        "C#" | "DB" => Some(1),
        "D" => Some(2),
        "D#" | "EB" => Some(3),
        "E" | "FB" => Some(4),
        "F" | "E#" => Some(5),
        "F#" | "GB" => Some(6),
        "G" => Some(7),
        "G#" | "AB" => Some(8),
        "A" => Some(9),
        "A#" | "BB" => Some(10),
        "B" | "CB" => Some(11),
        _ => None,
    }
}

// Converts a MIDI note number to its note name string (C, C#, etc.).
fn get_note_name(note_number: i16) -> &'static str {
    let note_names = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    let index = (note_number % 12 + 12) % 12; // Ensure positive modulo result
    note_names[index as usize]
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