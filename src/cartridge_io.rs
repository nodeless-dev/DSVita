use crate::cartridge_metadata::get_cartridge_metadata;
use crate::save_file::{SaveFile, MAX_SIZE};
use crate::utils::{rgb5_to_rgb8, HeapArrayU8};
use static_assertions::const_assert_eq;
use std::cmp::min;
use std::fs::File;
use std::io::ErrorKind;
use std::os::unix::fs::FileExt;
use std::path::PathBuf;
use std::sync::Arc;
use std::{io, mem};
use xxhash_rust::xxh32::xxh32;

#[derive(Clone, Copy)]
#[repr(C, packed)]
pub struct ArmValues {
    pub rom_offset: u32,
    pub entry_address: u32,
    pub ram_address: u32,
    pub size: u32,
}

#[derive(Clone, Copy)]
#[repr(C, packed)]
pub struct ArmOverlay {
    overlay_offset: u32,
    overlay_size: u32,
}

#[derive(Clone, Copy)]
#[repr(C, packed)]
pub struct CartridgeHeader {
    game_title: [u8; 12],
    pub game_code: [u8; 4],
    marker_code: [u8; 2],
    unit_code: u8,
    encryption_seed_select: u8,
    device_capacity: u8,
    reserved: [u8; 7],
    reserved1: u8,
    nds_region: u8,
    rom_version: u8,
    autostart: u8,
    pub arm9_values: ArmValues,
    pub arm7_values: ArmValues,
    file_name_table_offset: u32,
    file_name_table_size: u32,
    file_allocation_table_offset: u32,
    file_allocation_table_size: u32,
    arm9_overlay: ArmOverlay,
    arm7_overlay: ArmOverlay,
    port_setting_normal_commands: u32,
    port_setting_key1_commands: u32,
    pub icon_title_offset: u32,
    secure_area_checksum: u16,
    secure_area_delay: u16,
    arm9_auto_load_list_hook_ram_address: u32,
    arm7_auto_load_list_hook_ram_address: u32,
    secure_area_disable: [u8; 8],
    total_used_rom_size: u32,
    rom_header_size: u32,
    unknown: u32,
    reserve2: [u8; 0x24],
    reserved3: [u8; 0x10],
    nintendo_logo: [u8; 0x9C],
    nintendo_logo_checksum: u16,
    header_checksum: u16,
    debug_rom_offset: u32,
    debug_size: u32,
    debug_ram_address: u32,
    reserved4: [u8; 4],
    reserved5: [u8; 0x90],
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, message)
}

impl ArmValues {
    fn valid(self, len: u32, ram_end: u32) -> bool {
        self.rom_offset >= HEADER_SIZE as u32
            && (1..=4 * 1024 * 1024).contains(&{ self.size })
            && self.rom_offset.checked_add(self.size).is_some_and(|end| end <= len)
            && self.ram_address >= 0x02000000
            && self.ram_address.checked_add(self.size).is_some_and(|end| end <= ram_end)
            && (0x02000000..ram_end).contains(&{ self.entry_address })
    }

    fn read(self, file: &File) -> io::Result<Vec<u8>> {
        let mut code = vec![0; self.size as usize];
        file.read_exact_at(&mut code, self.rom_offset as u64)?;
        Ok(code)
    }
}

impl CartridgeHeader {
    fn read(file: &File) -> io::Result<(Self, u32, u32)> {
        let len = file.metadata()?.len();
        if !(HEADER_SIZE as u64..=512 << 20).contains(&len) {
            return Err(invalid("Invalid NDS file size"));
        }
        let len = len as u32;
        let mut raw = [0; HEADER_SIZE];
        file.read_exact_at(&mut raw, 0)?;
        let header: Self = unsafe { mem::transmute(raw) };
        if !header.arm9_values.valid(len, 0x03000000) || !header.arm7_values.valid(len, 0x04000000) {
            return Err(invalid("Invalid or truncated ARM program"));
        }
        for overlay in [header.arm9_overlay, header.arm7_overlay] {
            let size = overlay.overlay_size;
            if size > 0 && (size > 2 << 20 || size % size_of::<FsOverlayInfoHeader>() as u32 != 0 || overlay.overlay_offset.checked_add(size).is_none_or(|end| end > len)) {
                return Err(invalid("Invalid NDS overlay table"));
            }
        }
        Ok((header, len, xxh32(&raw, len)))
    }

    fn game_code(&self) -> u32 {
        u32::from_le_bytes(self.game_code)
    }
}

const HEADER_SIZE: usize = size_of::<CartridgeHeader>();
pub const HEADER_IN_RAM_SIZE: usize = 0x170;
const_assert_eq!(HEADER_SIZE, HEADER_IN_RAM_SIZE + 0x90);

#[derive(PartialEq, Eq)]
#[repr(C)]
pub struct FsOverlayInfoHeader {
    pub id: u32,
    pub ram_address: u32,
    pub ram_size: u32,
    pub bss_size: u32,
    pub sinit_init: u32,
    pub sinit_init_end: u32,
    pub file_id: u32,
    pub compressed_flag: u32,
}

impl FsOverlayInfoHeader {
    pub fn is_in_range(&self, addr: u32) -> bool {
        (self.ram_address..self.ram_address_end()).contains(&addr)
    }

    pub fn ram_address_end(&self) -> u32 {
        self.ram_address.saturating_add(self.ram_size)
    }

    pub fn address_end(&self) -> u32 {
        self.ram_address.saturating_add(self.total_size())
    }

    pub fn total_size(&self) -> u32 {
        self.ram_size.saturating_add(self.bss_size)
    }
}

const CARTRIDGE_PAGE_SIZE: usize = 4096;
const MAX_CARTRIDGE_CACHE: usize = 16 * 1024 * 1024;

const CACHE_SLOTS: usize = MAX_CARTRIDGE_CACHE / CARTRIDGE_PAGE_SIZE;

#[derive(Clone)]
pub struct CartridgePreview {
    file_path: PathBuf,
    pub file_name: String,
    header: CartridgeHeader,
}

impl CartridgePreview {
    pub fn new(file_path: PathBuf) -> io::Result<Self> {
        let (header, _, _) = CartridgeHeader::read(&File::open(&file_path)?)?;
        let file_name = file_path.file_name().and_then(|s| s.to_str()).ok_or_else(|| invalid("Invalid ROM name"))?.to_owned();
        Ok(CartridgePreview { file_path, file_name, header })
    }

    pub fn read_icon(&self) -> io::Result<[u32; 32 * 32]> {
        let mut icon = [0u32; 32 * 32];

        let offset = self.header.icon_title_offset;
        if offset == 0 {
            return Err(io::Error::from(ErrorKind::InvalidData));
        }

        let file = File::open(&self.file_path)?;

        let mut data = [0u8; 0x200];
        file.read_exact_at(&mut data, offset as u64 + 0x20)?;

        let mut palette = [0u8; 0x20];
        file.read_exact_at(&mut palette, offset as u64 + 0x20 + data.len() as u64)?;

        let mut tiles = [0u32; 32 * 32];
        for i in 0..icon.len() {
            let pal_index = (data[i / 2] >> ((i & 1) * 4)) & 0xF;
            if pal_index == 0 {
                tiles[i] = 0xFFFFFFFF;
            } else {
                let index = pal_index as usize * 2;
                let color = u16::from_le_bytes([palette[index], palette[index + 1]]);
                tiles[i] = rgb5_to_rgb8(color);
            }
        }

        for i in 0..4 {
            for j in 0..8 {
                for k in 0..4 {
                    let icon_start = 256 * i + 32 * j + 8 * k;
                    let tiles_start = 256 * i + 8 * j + 64 * k;
                    icon[icon_start..icon_start + 8].copy_from_slice(&tiles[tiles_start..tiles_start + 8])
                }
            }
        }

        Ok(icon)
    }

    pub fn read_title(&self) -> io::Result<String> {
        let offset = self.header.icon_title_offset;
        if offset == 0 {
            return Err(io::Error::from(ErrorKind::InvalidData));
        }

        let mut title = [0u8; 0x100];
        let file = File::open(&self.file_path)?;
        file.read_exact_at(&mut title, offset as u64 + 0x340)?;

        let title: [u16; 128] = std::array::from_fn(|i| u16::from_le_bytes([title[i * 2], title[i * 2 + 1]]));
        let nul_pos = title.iter().position(|b| *b == 0);
        let end = match nul_pos {
            None => title.len(),
            Some(pos) => pos,
        };

        match String::from_utf16(&title[..end]) {
            Ok(title) => Ok(title),
            Err(_) => Err(io::Error::from(ErrorKind::InvalidData)),
        }
    }

    pub fn get_game_code(&self) -> u32 {
        self.header.game_code()
    }
}

pub struct CartridgeIo {
    file: File,
    pub file_path: PathBuf,
    pub file_name: String,
    pub file_size: u32,
    pub header: CartridgeHeader,
    pub rom_id: u32,
    pub boot_code: [Vec<u8>; 2],
    content_pages: Vec<u16>,
    slot_pages: Vec<usize>,
    next_slot: usize,
    content_cache: HeapArrayU8<MAX_CARTRIDGE_CACHE>,
    pub save: Arc<SaveFile>,
    pub save_file_size: u32,
    pub overlays: Vec<FsOverlayInfoHeader>,
}

unsafe impl Send for CartridgeIo {}

impl CartridgeIo {
    pub fn from_preview(preview: CartridgePreview, save_file_path: PathBuf) -> io::Result<Self> {
        // Recheck the file opened for play. The preview may be stale.
        let file = File::open(&preview.file_path)?;
        let (header, file_size, seed) = CartridgeHeader::read(&file)?;
        let boot_code = [header.arm9_values.read(&file)?, header.arm7_values.read(&file)?];
        let rom_id = xxh32(&boot_code[1], xxh32(&boot_code[0], seed));
        let expected = get_cartridge_metadata(header.game_code()).map_or(0, |m| m.save_size as usize);
        let (save, save_file_size) = SaveFile::open(save_file_path, expected)?;

        Ok(CartridgeIo {
            file,
            file_path: preview.file_path,
            file_name: preview.file_name,
            file_size,
            header,
            boot_code,
            rom_id,
            content_pages: vec![u16::MAX; (file_size as usize).div_ceil(CARTRIDGE_PAGE_SIZE)],
            slot_pages: Vec::with_capacity(CACHE_SLOTS),
            next_slot: 0,
            content_cache: HeapArrayU8::default(),
            save: Arc::new(save),
            save_file_size,
            overlays: Vec::new(),
        })
    }

    // Constant-time page lookup. Recycle a single slot on a miss instead of
    // invalidating the entire 16 MiB cache while the game is streaming.
    fn get_page(&mut self, page: usize) -> io::Result<&[u8]> {
        let cached = self.content_pages[page];
        let slot = if cached != u16::MAX {
            cached as usize
        } else {
            let slot = self.next_slot;
            if slot < self.slot_pages.len() {
                self.content_pages[self.slot_pages[slot]] = u16::MAX;
            }
            let start = slot * CARTRIDGE_PAGE_SIZE;
            let offset = page * CARTRIDGE_PAGE_SIZE;
            let count = (self.file_size as usize - offset).min(CARTRIDGE_PAGE_SIZE);
            self.file.read_exact_at(&mut self.content_cache[start..start + count], offset as u64)?;
            if slot == self.slot_pages.len() {
                self.slot_pages.push(page);
            } else {
                self.slot_pages[slot] = page;
            }
            self.content_pages[page] = slot as u16;
            self.next_slot = (slot + 1) % CACHE_SLOTS;
            slot
        };
        let start = slot * CARTRIDGE_PAGE_SIZE;
        Ok(&self.content_cache[start..start + CARTRIDGE_PAGE_SIZE])
    }

    pub fn read_slice(&mut self, offset: u32, mut slice: &mut [u8]) -> io::Result<()> {
        let mut pos = offset as usize;
        while !slice.is_empty() && pos < self.file_size as usize {
            let within = pos % CARTRIDGE_PAGE_SIZE;
            let count = min(slice.len(), CARTRIDGE_PAGE_SIZE - within).min(self.file_size as usize - pos);
            let page = self.get_page(pos / CARTRIDGE_PAGE_SIZE)?;
            slice[..count].copy_from_slice(&page[within..within + count]);
            pos += count;
            slice = &mut slice[count..];
        }
        // Reads beyond a trimmed ROM must not expose stale bytes from another page.
        slice.fill(0xff);
        Ok(())
    }

    pub fn resize_save_file(&mut self, new_size: u32) {
        if new_size.is_power_of_two() && new_size as usize <= MAX_SIZE {
            self.save.grow(new_size as usize);
            self.save_file_size = new_size;
        }
    }

    pub fn read_save_buf(&self, addr: u32) -> u8 {
        self.save.read(addr)
    }

    pub fn write_save_buf(&self, addr: u32, value: u8) {
        self.save.write(self.save_file_size, addr, &[value]);
    }

    pub fn write_save_buf_slice(&self, addr: u32, buf: &[u8]) {
        self.save.write(self.save_file_size, addr, buf);
    }

    pub fn parse_overlays(&mut self) {
        const INFO_HEADER_SIZE: usize = size_of::<FsOverlayInfoHeader>();
        let mut id = 0;
        while (id * INFO_HEADER_SIZE as u32) < self.header.arm9_overlay.overlay_size {
            let offset = id * INFO_HEADER_SIZE as u32;
            let mut header = [0u8; INFO_HEADER_SIZE];
            if self.read_slice(self.header.arm9_overlay.overlay_offset + offset, &mut header).is_err() {
                break;
            }
            let header: FsOverlayInfoHeader = unsafe { mem::transmute(header) };
            if header.ram_address.checked_add(header.ram_size).and_then(|end| end.checked_add(header.bss_size)).is_none() {
                break;
            }
            self.overlays.push(header);
            id += 1;
        }
    }
}

const KEY1_BUF_SIZE: usize = 0x412;

pub struct Key1 {
    key_buf: [u32; KEY1_BUF_SIZE],
}

impl Key1 {
    fn crypt(&self, data: &mut [u32; 2], iter: impl IntoIterator<Item = usize>, x_end_index: usize, y_end_index: usize) {
        let mut y = data[0];
        let mut x = data[1];
        for i in iter {
            let z = [self.key_buf[i] ^ x];
            let (_, z_aligned, _) = unsafe { z.align_to::<u8>() };
            x = self.key_buf[0x12 + z_aligned[3] as usize];
            x = x.wrapping_add(self.key_buf[0x112 + z_aligned[2] as usize]);
            x ^= self.key_buf[0x212 + z_aligned[1] as usize];
            x = x.wrapping_add(self.key_buf[0x312 + z_aligned[0] as usize]);
            x ^= y;
            y = z[0];
        }
        data[0] = x ^ self.key_buf[x_end_index];
        data[1] = y ^ self.key_buf[y_end_index];
    }

    fn encrypt(&self, data: &mut [u32; 2]) {
        self.crypt(data, 0..0x10, 0x10, 0x11);
    }

    fn decrypt(&self, data: &mut [u32; 2]) {
        self.crypt(data, (0x02..0x12).rev(), 0x1, 0x0);
    }

    fn apply_keycode(&mut self, keycode: &mut [u32; 3], modulo: u32) {
        self.encrypt((&mut keycode[1..3]).try_into().unwrap());
        self.encrypt((&mut keycode[..2]).try_into().unwrap());

        let mut scratch = [0u32; 2];
        for i in 0..0x12 {
            self.key_buf[i] ^= u32::from_be(keycode[i % modulo as usize]);
        }
        for i in (0..0x411).step_by(2) {
            self.encrypt(&mut scratch);
            self.key_buf[i] = scratch[1];
            self.key_buf[i + 1] = scratch[0];
        }
    }

    fn new(id_code: u32, level: u8, modulo: u32) -> Self {
        let mut instance = Key1 { key_buf: [0u32; KEY1_BUF_SIZE] };

        let mut keycode = [id_code, id_code >> 1, id_code << 1];
        if level >= 1 {
            instance.apply_keycode(&mut keycode, modulo);
        }
        if level >= 2 {
            instance.apply_keycode(&mut keycode, modulo);
        }
        keycode[1] = keycode[1].wrapping_mul(2);
        keycode[2] >>= 1;
        if level >= 3 {
            instance.apply_keycode(&mut keycode, modulo);
        }
        instance
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn rejects_bad_programs_and_overlays_before_boot() {
        let path = std::env::temp_dir().join(format!("invalid-{}.nds", std::process::id()));
        let mut bytes = [0; 1024];
        for i in [0x20, 0x30] {
            for (j, value) in [512u32, 0x02000000, 0x02000000, 512].into_iter().enumerate() {
                let start = i + j * 4;
                bytes[start..start + 4].copy_from_slice(&value.to_le_bytes());
            }
        }
        fs::write(&path, bytes).unwrap();
        let preview = CartridgePreview::new(path.clone()).unwrap();
        for field in [0x20, 0x24, 0x28, 0x2c, 0x30, 0x34, 0x38, 0x3c, 0x54, 0x5c] {
            let mut bad = bytes;
            bad[field..field + 4].fill(0xff);
            fs::write(&path, bad).unwrap();
            assert!(CartridgePreview::new(path.clone()).is_err());
        }
        fs::write(&path, &bytes[..1023]).unwrap();
        assert!(CartridgeIo::from_preview(preview, path.with_extension("sav")).is_err());
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn recycled_rom_pages_do_not_leak_into_trimmed_reads() {
        let path = std::env::temp_dir().join(format!("cache-{}.nds", std::process::id()));
        let mut bytes = [0; 1024];
        for i in [0x20, 0x30] {
            bytes[i..i + 16].copy_from_slice(&[0, 2, 0, 0, 0, 0, 0, 2, 0, 0, 0, 2, 0, 2, 0, 0]);
        }
        let file = File::create(&path).unwrap();
        file.write_all_at(&bytes, 0).unwrap();
        file.write_all_at(&[33], MAX_CARTRIDGE_CACHE as u64).unwrap();
        drop(file);
        let mut cart = CartridgeIo::from_preview(CartridgePreview::new(path.clone()).unwrap(), path.with_extension("sav")).unwrap();
        for i in 0..CACHE_SLOTS {
            cart.get_page(i).unwrap();
        }
        let mut buf = [0; 4];
        cart.read_slice(MAX_CARTRIDGE_CACHE as u32 - 1, &mut buf).unwrap();
        assert_eq!(buf, [0, 33, 255, 255]);
        assert_eq!(cart.content_pages[0], u16::MAX);
        assert_eq!(cart.content_pages[1], 1);
        assert_eq!(cart.get_page(0).unwrap()[0x21], 2);
        fs::remove_file(path).unwrap();
    }
}
