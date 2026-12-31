mod cmdline;
#[cfg(target_arch = "x86_64")]
mod disk;
mod filesystem;
#[cfg(target_arch = "x86_64")]
mod initrd;
#[cfg_attr(not(target_arch = "x86_64"), allow(dead_code))]
mod nic;
#[cfg(target_arch = "x86_64")]
mod nvme;
#[cfg(target_arch = "x86_64")]
mod pcspk;
#[cfg_attr(not(target_arch = "x86_64"), allow(dead_code))]
mod power;
mod serial;
mod stderr;
mod stdout;
mod tty;

use alloc::sync::Arc;

use super::VfsDirectory;

pub(super) fn get_fs<T>(_device: Option<T>) -> Result<Arc<dyn VfsDirectory>, ()>
where
    T: fatfs::ReadWriteSeek + Send + 'static,
{
    Ok(Arc::new(filesystem::DevFileSystem))
}
