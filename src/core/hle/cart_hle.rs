use crate::core::emu::Emu;
use crate::core::hle::arm7_hle::IpcFifoTag;
use crate::core::CpuType::ARM7;
use crate::logging::debug_println;
use crate::savestate::Savestate;

#[derive(Savestate)]
pub(super) struct CartHle {
    cmd: u32,
    data_pos: u32,
    buffer: u32,
}

impl CartHle {
    pub(super) fn new() -> Self {
        CartHle { cmd: 0, data_pos: 0, buffer: 0 }
    }
}

impl Emu {
    pub(super) fn cart_hle_ipc_recv(&mut self, data: u32) {
        if self.hle.cart.data_pos == 0 {
            self.hle.cart.cmd = data;
        }

        match self.hle.cart.cmd {
            0 => {
                if self.hle.cart.data_pos == 1 {
                    self.hle.cart.buffer = data;
                    self.arm7_hle_send_ipc_fifo(IpcFifoTag::Filesystem, 0x1, true);
                    self.hle.cart.data_pos = 0;
                    return;
                }
            }
            2 => {
                if self.cartridge.io.save_file_size == 0 {
                    let save_param = self.mem_read::<{ ARM7 }, u32>(self.hle.cart.buffer + 0x4);
                    let save_size_shift = (save_param >> 8) & 0xFF;
                    self.cartridge.io.resize_save_file(1u32.checked_shl(save_size_shift).unwrap_or(0));
                }
                self.arm7_hle_send_ipc_fifo(IpcFifoTag::Filesystem, 0x1, true);
                self.hle.cart.data_pos = 0;
                return;
            }
            6 => {
                let offset = self.mem_read::<{ ARM7 }, u32>(self.hle.cart.buffer + 0x0C);
                let dst = self.mem_read::<{ ARM7 }, u32>(self.hle.cart.buffer + 0x10);
                let len = self.mem_read::<{ ARM7 }, u32>(self.hle.cart.buffer + 0x14);

                let size = self.cartridge.io.save_file_size;
                if size != 0 && len <= size {
                    let mut buf = [0; 512];
                    let mut done = 0;
                    while done < len {
                        let addr = offset.wrapping_add(done) & (size - 1);
                        let count = (len - done).min(size - addr).min(buf.len() as u32);
                        self.cartridge.io.save.read_slice(addr, &mut buf[..count as usize]);
                        for i in 0..count {
                            self.mem_write::<{ ARM7 }, u8>(dst.wrapping_add(done + i), buf[i as usize]);
                        }
                        done += count;
                    }
                }

                self.arm7_hle_send_ipc_fifo(IpcFifoTag::Filesystem, 0x1, true);
                self.hle.cart.data_pos = 0;
                return;
            }
            7 | 8 => {
                let src = self.mem_read::<{ ARM7 }, u32>(self.hle.cart.buffer + 0x0C);
                let offset = self.mem_read::<{ ARM7 }, u32>(self.hle.cart.buffer + 0x10);
                let len = self.mem_read::<{ ARM7 }, u32>(self.hle.cart.buffer + 0x14);

                let size = self.cartridge.io.save_file_size;
                if size != 0 {
                    let addr = offset & (size - 1);
                    let len = len.min(size - addr);
                    let mut buf = [0; 512];
                    for start in (0..len).step_by(buf.len()) {
                        let count = (len - start).min(buf.len() as u32);
                        for i in 0..count {
                            buf[i as usize] = self.mem_read::<{ ARM7 }, u8>(src.wrapping_add(start + i));
                        }
                        self.cartridge.io.write_save_buf_slice(addr + start, &buf[..count as usize]);
                    }
                }

                self.arm7_hle_send_ipc_fifo(IpcFifoTag::Filesystem, 0x1, true);
                self.hle.cart.data_pos = 0;
                return;
            }
            9 => {
                self.arm7_hle_send_ipc_fifo(IpcFifoTag::Filesystem, 0x1, true);
                self.hle.cart.data_pos = 0;
                return;
            }
            _ => debug_println!("cart save: unknown cmd {:x}", self.hle.cart.cmd),
        }

        self.hle.cart.data_pos += 1;
    }
}
