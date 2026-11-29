use std::{fs, io::{self, BufRead, Write}, path::PathBuf};

fn field<'a>(line: &'a str, key: &str) -> &'a str {
    line.split_once(&format!("\"{key}\":\"")).unwrap().1.split_once('"').unwrap().0
}
fn wav(rate: u32, sample: i16) -> Vec<u8> {
    let mut bytes = b"RIFF".to_vec();
    bytes.extend(38u32.to_le_bytes());
    bytes.extend(b"WAVEfmt ");
    bytes.extend(16u32.to_le_bytes());
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(rate.to_le_bytes());
    bytes.extend((rate * 2).to_le_bytes());
    bytes.extend(2u16.to_le_bytes());
    bytes.extend(16u16.to_le_bytes());
    bytes.extend(b"data");
    bytes.extend(2u32.to_le_bytes());
    bytes.extend(sample.to_le_bytes());
    bytes
}
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let arg = |key: &str| args.windows(2).find(|pair| pair[0] == key).map(|pair| pair[1].clone()).unwrap();
    let family = arg("--family");
    let input_dir = PathBuf::from(arg("--input-dir"));
    let output_dir = PathBuf::from(arg("--output-dir"));
    let log_path = PathBuf::from(arg("--log"));
    let mut log = fs::OpenOptions::new().create(true).append(true).open(log_path).unwrap();
    let rvc = family == "rvc-v2";
    let silero = family == "silero-tts";
    let empty_ack = matches!(family.as_str(), "f5-tts" | "fish-speech-1.5");
    let mut loaded = false;
    let mut warm = false;
    let mut kind = false;
    writeln!(log, "start").unwrap();
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        let id = field(&line, "id");
        let command = field(&line, "command");
        writeln!(log, "{command}").unwrap();
        let result = match command {
            "capabilities" if rvc => r#"{"backend":"cpu","name":"rvc_fixture","rvc_capability":{"kind":"voice_conversion","hot_voice_switch":true,"output_sample_rate_hz":40000}}"#.to_string(),
            "capabilities" if silero => r#"{"backend":"cpu","service":"tts","silero_contract_version":1}"#.to_string(),
            "capabilities" => r#"{"backend":"cpu","service":"tts","model_id":"fixture","tts_contract_version":1}"#.to_string(),
            "load" => { loaded = true; if empty_ack { "{}" } else if silero { r#"{"phase":"loaded"}"# } else { r#"{"loaded":true}"# }.into() },
            "warmup" => { assert!(loaded && !warm); warm = true; if empty_ack { "{}" } else if silero { r#"{"phase":"ready"}"# } else { r#"{"warm":true}"# }.into() },
            "status" if rvc => format!(r#"{{"phase":"{}","name":"rvc_fixture","backend":"cpu"}}"#, if warm { "ready" } else { "loaded" }),
            "status" if silero => r#"{"phase":"ready","speaker_names":["default"],"sample_rates":[48000]}"#.into(),
            "status" => r#"{"phase":"ready","model_id":"fixture","backend":"cpu"}"#.into(),
            "set_voice" => {
                assert!(rvc && loaded && warm);
                let voice = field(&line, "voice");
                if voice.ends_with("reject.pth") {
                    println!(r#"{{"version":1,"id":"{id}","ok":false,"result":null,"error":"fixture rejects voice"}}"#);
                    io::stdout().flush().unwrap();
                    continue;
                }
                kind = voice.ends_with("kind.pth");
                let index = if kind { assert!(line.contains("\"index\":null")); "null".to_owned() } else { format!("\"{}\"", field(&line,"index")) };
                warm = false;
                format!(r#"{{"loaded":true,"warm":false,"voice":"{voice}","index":{index}}}"#)
            }
            "infer" => {
                assert!(loaded && warm);
                let (rate, sample, hash) = if rvc {
                    if kind { (40000,222,"abb48ab7469c2cbe975bbac3b1abfa91c0ace45fae46daa96df9233688bc1e76") } else { (40000,111,"4c1768c14b7b1158a12ed00ced29e197530e1b22ae7acf0e3fd3dbf661bdb1cc") }
                } else if silero { (48000,1,"5def4207fc7f2942f4c2fc26b07179f2adce3648e9830e1785dd0fe7b22f559d") }
                else if family == "fish-speech-1.5" { (44100,1,"1a285127c827345c144e37c137a35e14e3edcd11c371db916992317ccf2292a9") }
                else { (24000,1,"09d4e9ad46768eda32b4181a5f8cbe3602dae02c61f4ca5aafae36582ccc6d1a") };
                let output = output_dir.join("output.wav");
                assert!(!output.exists());
                fs::write(output, wav(rate, sample)).unwrap();
                let descriptor = format!(r#"{{"file_name":"output.wav","size_bytes":46,"sha256":"{hash}"}}"#);
                if rvc {
                    let source = fs::read(input_dir.join(field(&line,"file_name"))).unwrap();
                    assert_eq!(source.len(),46);
                    let input_rate = u32::from_le_bytes(source[24..28].try_into().unwrap());
                    assert!(matches!(input_rate,24000|44100|48000));
                    writeln!(log,"input_rate:{input_rate}").unwrap();
                    format!(r#"{{"output":{descriptor},"input_sample_rate_hz":{input_rate},"input_samples":1,"sample_rate_hz":40000,"output_samples":1}}"#)
                } else if silero { format!(r#"{{"silero_version":1,"sample_rate_hz":48000,"audio":{descriptor}}}"#) }
                else {
                    assert!(line.contains("\"reference_text\":\"fixture transcript\""));
                    assert!(fs::read(input_dir.join(field(&line,"file_name"))).is_ok());
                    format!(r#"{{"tts_version":1,"sample_rate_hz":{rate},"output":{descriptor}}}"#)
                }
            }
            "unload" => { loaded = false; warm = false; "{}".into() },
            "shutdown" => "{}".into(),
            _ => panic!("unexpected command {command}"),
        };
        println!(r#"{{"version":1,"id":"{id}","ok":true,"result":{result},"error":null}}"#);
        io::stdout().flush().unwrap();
        if command == "shutdown" { break; }
    }
}
