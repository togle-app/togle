//! Puts Togle's icon and name into the Windows program. Explorer, shortcuts, the taskbar, Task Manager and
//! notifications show them.
//!
//! A resource compiler comes with Visual Studio or MinGW and not with Rust, so this writes the object file
//! itself. It has the form that Microsoft's tools give resources, which both the MSVC and the LLVM linker take.

use std::{env, error::Error, fs, path::Path};

const FILE: &str = "../../build/icon.ico";

// The numbers that Windows gives to kinds of resources, in the order of the directory.
const PICTURE: u16 = 3;
const ICON: u16 = 14;
const VERSION: u16 = 16;
const US_ENGLISH: u16 = 0x409;

struct Resource {
    kind: u16,
    id: u16,
    data: Vec<u8>,
}

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo::rerun-if-changed=build.rs");
    // The note about a crash names the optimization level.
    println!(
        "cargo::rustc-env=TOGLE_OPT_LEVEL={}",
        env::var("OPT_LEVEL")?
    );
    // The phone apps use this crate as a library, without a window or a program.
    if env::var("CARGO_CFG_TARGET_OS")? != "windows"
        || env::var_os("CARGO_FEATURE_WINDOW").is_none()
    {
        return Ok(());
    }
    println!("cargo::rerun-if-changed={FILE}");
    // IMAGE_FILE_MACHINE and IMAGE_REL_…_ADDR32NB in the description of the PE format.
    let (machine, relocation) = match env::var("CARGO_CFG_TARGET_ARCH")?.as_str() {
        "x86_64" => (0x8664, 3),
        "aarch64" => (0xaa64, 2),
        other => {
            println!(
                "cargo::warning=The program gets no icon. terminal/build.rs does not support {other}."
            );
            return Ok(());
        }
    };
    let mut resources = icon(&fs::read(FILE)?);
    resources.push(Resource {
        kind: VERSION,
        id: 1,
        data: version(),
    });
    let object = Path::new(&env::var("OUT_DIR")?).join("resources.o");
    fs::write(&object, object_file(machine, relocation, &resources))?;
    println!(
        "cargo::rustc-link-arg-bin=togle-native-terminal={}",
        object.display()
    );
    Ok(())
}

/// The pictures of an .ico file as they are, and the list of them.
fn icon(file: &[u8]) -> Vec<Resource> {
    let number = |at: usize| u32::from_le_bytes(file[at..at + 4].try_into().unwrap()) as usize;
    let mut list = file[..6].to_vec();
    let mut resources = Vec::new();
    for id in 1..=u16::from_le_bytes([file[4], file[5]]) {
        let entry = 16 * usize::from(id) - 10;
        let (size, start) = (number(entry + 8), number(entry + 12));
        resources.push(Resource {
            kind: PICTURE,
            id,
            data: file[start..start + size].to_vec(),
        });
        // The list has the number of a picture where the file has its position.
        list.extend(&file[entry..entry + 12]);
        list.extend(id.to_le_bytes());
    }
    resources.push(Resource {
        kind: ICON,
        id: 1,
        data: list,
    });
    resources
}

/// The details in the properties of the file. Windows uses the description as the name of the app.
fn version() -> Vec<u8> {
    let part = |name| env::var(name).map_or(0, |value| value.parse().unwrap_or(0));
    let number = [
        part("CARGO_PKG_VERSION_MAJOR") << 16 | part("CARGO_PKG_VERSION_MINOR"),
        part("CARGO_PKG_VERSION_PATCH") << 16,
    ];
    let mut fixed = Vec::new();
    numbers(&mut fixed, &[0xfeef_04bd, 0x1_0000]);
    // The version of the file, and the same for the product.
    numbers(&mut fixed, &[number, number].concat());
    // No flags, for Windows NT, a program, no kind of driver and no date.
    numbers(&mut fixed, &[0x3f, 0, 0x4_0004, 1, 0, 0, 0]);
    let text = |name, value| block(name, true, &wide(value), &[]);
    let strings = [
        text("FileDescription", "Togle Native Dev"),
        text("FileVersion", env!("CARGO_PKG_VERSION")),
        text("ProductName", "Togle"),
        text("ProductVersion", env!("CARGO_PKG_VERSION")),
    ];
    // US English in UTF-16, as text and as two numbers.
    let strings = block("040904b0", true, &[], &strings);
    let language = block("Translation", false, &[0x09, 0x04, 0xb0, 0x04], &[]);
    block(
        "VS_VERSION_INFO",
        false,
        &fixed,
        &[
            block("StringFileInfo", true, &[], &[strings]),
            block("VarFileInfo", true, &[], &[language]),
        ],
    )
}

/// One block of the details: its length, the length and form of its value, its name, the value and the blocks inside.
fn block(name: &str, text: bool, value: &[u8], inside: &[Vec<u8>]) -> Vec<u8> {
    let length = if text { value.len() / 2 } else { value.len() };
    let mut block = vec![0, 0];
    block.extend((length as u16).to_le_bytes());
    block.extend(u16::from(text).to_le_bytes());
    block.extend(wide(name));
    for part in [value].into_iter().chain(inside.iter().map(Vec::as_slice)) {
        block.resize(block.len().next_multiple_of(4), 0);
        block.extend(part);
    }
    let length = block.len() as u16;
    block[..2].copy_from_slice(&length.to_le_bytes());
    block
}

fn wide(text: &str) -> Vec<u8> {
    text.encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect()
}

/// An object file with a section for the directory and one for the data. It has no time in it,
/// so the same icon always gives the same file.
fn object_file(machine: u16, relocation: u16, resources: &[Resource]) -> Vec<u8> {
    const TABLE: u32 = 1 << 31;
    const READABLE: usize = 0x4000_0040;
    // The directory has a table of kinds, then one of numbers for each kind, then one of languages for each
    // resource, and at the end the places of the data. An entry has the position of what it leads to.
    let kinds: Vec<_> = resources.chunk_by(|a, b| a.kind == b.kind).collect();
    let mut next = 16 + 8 * kinds.len() as u32;
    let mut place = |size: usize| {
        next += size as u32;
        next - size as u32
    };
    let mut directory = Vec::new();
    let entries = kinds
        .iter()
        .map(|kind| (kind[0].kind, TABLE | place(16 + 8 * kind.len())));
    table(&mut directory, entries.collect());
    for kind in &kinds {
        let entries = kind.iter().map(|resource| (resource.id, TABLE | place(24)));
        table(&mut directory, entries.collect());
    }
    for _ in resources {
        table(&mut directory, vec![(US_ENGLISH, place(16))]);
    }
    let (mut data, mut relocations) = (Vec::new(), Vec::new());
    for resource in resources {
        // The linker adds the place of the data section, symbol 0, to the first number.
        numbers(&mut relocations, &[directory.len(), 0]);
        relocations.extend(relocation.to_le_bytes());
        numbers(&mut directory, &[data.len(), resource.data.len(), 0, 0]);
        data.extend(&resource.data);
        data.resize(data.len().next_multiple_of(8), 0);
    }

    let directory_at = 20 + 2 * 40;
    let data_at = directory_at + directory.len();
    let relocations_at = data_at + data.len();
    let mut file = Vec::new();
    file.extend(machine.to_le_bytes());
    file.extend(2u16.to_le_bytes());
    // No time, then one symbol after the relocations, and no flags.
    numbers(&mut file, &[0, relocations_at + relocations.len(), 1, 0]);
    // Each section has a name, no address yet, its size and place, its relocations, no line numbers, and
    // the flags for data that the program can read.
    file.extend(b".rsrc$01");
    numbers(&mut file, &[0, 0, directory.len(), directory_at]);
    numbers(&mut file, &[relocations_at, 0, resources.len(), READABLE]);
    file.extend(b".rsrc$02");
    numbers(&mut file, &[0, 0, data.len(), data_at]);
    numbers(&mut file, &[0, 0, 0, READABLE]);
    file.extend(directory);
    file.extend(data);
    file.extend(relocations);
    // The symbol: its name, position, section, type and scope. Then an empty list of long names.
    file.extend(b"resource\0\0\0\0\x02\0\0\0\x03\0");
    numbers(&mut file, &[4]);
    file
}

fn table(directory: &mut Vec<u8>, entries: Vec<(u16, u32)>) {
    // No flags, time, version or entries with a name.
    directory.extend([0; 14]);
    directory.extend((entries.len() as u16).to_le_bytes());
    for (id, target) in entries {
        directory.extend(u32::from(id).to_le_bytes());
        directory.extend(target.to_le_bytes());
    }
}

fn numbers(file: &mut Vec<u8>, values: &[usize]) {
    for value in values {
        file.extend((*value as u32).to_le_bytes());
    }
}
