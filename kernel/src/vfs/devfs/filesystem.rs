use alloc::sync::Arc;
use alloc::vec;
use spin::Mutex;

use crate::vfs::{DirEntry, SnapshotDirectory, VfsDirHandle, VfsDirectory, VfsFile};

pub(super) struct DevFileSystem;

impl VfsDirectory for DevFileSystem {
    fn file(&self, path: &str) -> Result<Arc<Mutex<dyn VfsFile + '_>>, ()> {
        if path == "/virgl" {
            return crate::virtio_gpu::virgl_user::open();
        }
        if crate::virtio_gpu::abi::venus::DEVICE.strip_prefix("/dev") == Some(path) {
            return crate::virtio_gpu::virgl_user::open_venus();
        }
        if let Ok(file) = super::disk::open(path) {
            Ok(file)
        } else if let Ok(file) = super::nvme::open(path) {
            Ok(file)
        } else if let Ok(file) = crate::blockdev::usb::open(path) {
            Ok(file)
        } else if let Ok(file) = super::initrd::open(path) {
            Ok(file)
        } else if let Ok(file) = super::stdout::open(path) {
            Ok(file)
        } else if let Ok(file) = super::stderr::open(path) {
            Ok(file)
        } else if let Ok(file) = super::tty::open(path) {
            Ok(file)
        } else if let Ok(file) = super::serial::open(path) {
            Ok(file)
        } else if let Ok(file) = super::cmdline::open(path) {
            Ok(file)
        } else if let Ok(file) = super::pcspk::open(path) {
            Ok(file)
        } else if let Ok(file) = super::power::open(path) {
            Ok(file)
        } else if let Ok(file) = super::nic::open(path) {
            Ok(file)
        } else {
            Err(())
        }
    }

    fn directory(&self, path: &str) -> Result<Arc<Mutex<dyn VfsDirHandle + '_>>, ()> {
        if path != "/" && !path.is_empty() {
            return Err(());
        }

        let mut entries = vec![
            DirEntry::new(false, "initrd"),
            DirEntry::new(false, "stdout"),
            DirEntry::new(false, "stderr"),
            DirEntry::new(false, "tty"),
            DirEntry::new(false, "serial"),
            DirEntry::new(false, "cmdline"),
            DirEntry::new(false, "pcspk"),
            DirEntry::new(false, "power"),
        ];

        if crate::virtio_gpu::virgl_user::available() {
            entries.push(DirEntry::new(false, "virgl"));
        }
        if crate::virtio_gpu::virgl_user::venus_available() {
            entries.push(DirEntry::new(false, "venus"));
        }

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

        Ok(Arc::new(Mutex::new(SnapshotDirectory::new(entries))))
    }

    fn create_file_or_open_existing(&self, path: &str) -> Result<Arc<Mutex<dyn VfsFile + '_>>, ()> {
        self.file(path)
    }

    fn remove(&self, _path: &str) -> bool {
        false
    }
}
