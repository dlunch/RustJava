use alloc::boxed::Box;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct FileDescriptorId(u32);

impl FileDescriptorId {
    pub fn new(id: u32) -> Self {
        Self(id)
    }

    pub fn id(&self) -> u32 {
        self.0
    }
}

#[derive(Debug)]
pub enum IOError {
    Unsupported,
    NotFound,
    Io,
}

pub type IOResult<T> = Result<T, IOError>;
pub type FileSize = u64;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FileOpenOptions {
    pub read: bool,
    pub write: bool,
    pub append: bool,
    pub truncate: bool,
    pub create: bool,
}

#[derive(Eq, PartialEq)]
pub enum FileType {
    File,
    Directory,
}

pub struct FileStat {
    pub size: FileSize,
    pub r#type: FileType,
}

#[async_trait::async_trait]
pub trait File: Send + Sync {
    async fn read(&self, buf: &mut [u8]) -> IOResult<usize>;
    async fn write(&self, buf: &[u8]) -> IOResult<usize>;
    async fn seek(&self, pos: FileSize) -> IOResult<()>;
    async fn tell(&self) -> IOResult<FileSize>;
    async fn set_len(&self, len: FileSize) -> IOResult<()>;
    async fn metadata(&self) -> IOResult<FileStat>;
}
