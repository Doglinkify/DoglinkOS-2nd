use alloc::sync::Arc;
use alloc::vec;
#[cfg(target_arch = "x86_64")]
use alloc::vec::Vec;
use spin::Mutex;

use crate::vfs::{DirEntry, SnapshotDirectory, VfsDirHandle, VfsDirectory, VfsFile};

pub(super) struct DevFileSystem;

#[cfg(target_arch = "x86_64")]
fn add_x86_entries(mut entries: Vec<DirEntry>) -> Vec<DirEntry> {
    for (idx, _) in crate::blockdev::ahci::AHCI.iter().enumerate() {
        entries.push(DirEntry::new(false, &alloc::format!("disk{idx}")));
    }

    for (device_idx, device) in crate::blockdev::nvme::NVME.iter().enumerate() {
        for namespace_idx in 0..device.len() {
            entries.push(DirEntry::new(
                false,
                &alloc::format!("nvme{device_idx}-{namespace_idx}"),
            ));
        }
    }

    for (id, _) in crate::blockdev::usb::online_devices() {
        entries.push(DirEntry::new(false, &crate::blockdev::usb::name(id)));
    }

    for i in 0..crate::net::NICS.lock().len() {
        entries.push(DirEntry::new(false, &alloc::format!("nic{i}")));
    }

    entries
}

impl VfsDirectory for DevFileSystem {
    fn file(&self, path: &str) -> Result<Arc<Mutex<dyn VfsFile + '_>>, ()> {
        #[cfg(target_arch = "x86_64")]
        if let Ok(file) = super::disk::open(path) {
            return Ok(file);
        }
        #[cfg(target_arch = "x86_64")]
        if let Ok(file) = super::nvme::open(path) {
            return Ok(file);
        }
        #[cfg(target_arch = "x86_64")]
        if let Ok(file) = crate::blockdev::usb::open(path) {
            return Ok(file);
        }
        #[cfg(target_arch = "x86_64")]
        if let Ok(file) = super::initrd::open(path) {
            return Ok(file);
        }
        if let Ok(file) = super::stdout::open(path) {
            return Ok(file);
        }
        if let Ok(file) = super::stderr::open(path) {
            return Ok(file);
        }
        if let Ok(file) = super::tty::open(path) {
            return Ok(file);
        }
        if let Ok(file) = super::serial::open(path) {
            return Ok(file);
        }
        if let Ok(file) = super::cmdline::open(path) {
            return Ok(file);
        }
        #[cfg(target_arch = "x86_64")]
        if let Ok(file) = super::pcspk::open(path) {
            return Ok(file);
        }
        #[cfg(target_arch = "x86_64")]
        if let Ok(file) = super::power::open(path) {
            return Ok(file);
        }
        #[cfg(target_arch = "x86_64")]
        if let Ok(file) = super::nic::open(path) {
            return Ok(file);
        }
        Err(())
    }

    fn directory(&self, path: &str) -> Result<Arc<Mutex<dyn VfsDirHandle + '_>>, ()> {
        if path != "/" && !path.is_empty() {
            return Err(());
        }

        let entries = vec![
            #[cfg(target_arch = "x86_64")]
            DirEntry::new(false, "initrd"),
            DirEntry::new(false, "stdout"),
            DirEntry::new(false, "stderr"),
            DirEntry::new(false, "tty"),
            DirEntry::new(false, "serial"),
            DirEntry::new(false, "cmdline"),
            #[cfg(target_arch = "x86_64")]
            DirEntry::new(false, "pcspk"),
            #[cfg(target_arch = "x86_64")]
            DirEntry::new(false, "power"),
        ];

        #[cfg(target_arch = "x86_64")]
        let entries = add_x86_entries(entries);
        Ok(Arc::new(Mutex::new(SnapshotDirectory::new(entries))))
    }

    fn create_file_or_open_existing(&self, path: &str) -> Result<Arc<Mutex<dyn VfsFile + '_>>, ()> {
        self.file(path)
    }

    fn remove(&self, _path: &str) -> bool {
        false
    }
}
