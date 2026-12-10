//! Common transport compatibility for the errors owned by each backend crate.
//! Each crate chooses its own domain variants and dependency errors.

#[doc(hidden)]
#[macro_export]
macro_rules! backend_error {
    ($name:ident $(, $variant:ident($source:path))*) => {
        #[derive(Debug)]
        pub enum $name {
            Io(std::io::Error),
            Refused(Box<dyn std::error::Error + Send + Sync>),
            InvalidData(Box<dyn std::error::Error + Send + Sync>),
            Missing(Box<dyn std::error::Error + Send + Sync>),
            Conflict(Box<dyn std::error::Error + Send + Sync>),
            Busy(Box<dyn std::error::Error + Send + Sync>),
            Denied(Box<dyn std::error::Error + Send + Sync>),
            Unavailable(Box<dyn std::error::Error + Send + Sync>),
            TimedOut(Box<dyn std::error::Error + Send + Sync>),
            Failure(Box<dyn std::error::Error + Send + Sync>),
            Transport(std::io::ErrorKind, Box<dyn std::error::Error + Send + Sync>),
            $($variant($source),)*
        }

        impl $name {
            pub fn with_kind(
                kind: std::io::ErrorKind,
                detail: impl Into<Box<dyn std::error::Error + Send + Sync>>,
            ) -> Self {
                use std::io::ErrorKind::*;
                let detail = detail.into();
                match kind {
                    InvalidInput => Self::Refused(detail),
                    InvalidData => Self::InvalidData(detail),
                    NotFound => Self::Missing(detail),
                    AlreadyExists => Self::Conflict(detail),
                    WouldBlock => Self::Busy(detail),
                    PermissionDenied => Self::Denied(detail),
                    NotConnected => Self::Unavailable(detail),
                    TimedOut => Self::TimedOut(detail),
                    Other => Self::Failure(detail),
                    _ => Self::Transport(kind, detail),
                }
            }

            pub fn failure(detail: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> Self {
                Self::Failure(detail.into())
            }

            pub fn kind(&self) -> std::io::ErrorKind {
                use std::io::ErrorKind::*;
                match self {
                    Self::Io(error) => error.kind(),
                    Self::Refused(_) => InvalidInput,
                    Self::InvalidData(_) => InvalidData,
                    Self::Missing(_) => NotFound,
                    Self::Conflict(_) => AlreadyExists,
                    Self::Busy(_) => WouldBlock,
                    Self::Denied(_) => PermissionDenied,
                    Self::Unavailable(_) => NotConnected,
                    Self::TimedOut(_) => TimedOut,
                    Self::Failure(_) => Other,
                    Self::Transport(kind, _) => *kind,
                    $(Self::$variant(error) => error.kind(),)*
                }
            }

            pub fn get_ref(&self) -> Option<&(dyn std::error::Error + Send + Sync + 'static)> {
                match self {
                    Self::Io(error) => error.get_ref(),
                    Self::Refused(detail) | Self::InvalidData(detail) | Self::Missing(detail)
                    | Self::Conflict(detail) | Self::Busy(detail) | Self::Denied(detail)
                    | Self::Unavailable(detail) | Self::TimedOut(detail) | Self::Failure(detail)
                    | Self::Transport(_, detail) => Some(detail.as_ref()),
                    $(Self::$variant(error) => error.get_ref(),)*
                }
            }

            pub fn raw_os_error(&self) -> Option<i32> {
                match self {
                    Self::Io(error) => error.raw_os_error(),
                    $(Self::$variant(error) => error.raw_os_error(),)*
                    _ => None,
                }
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                match self {
                    Self::Io(error) => error.fmt(formatter),
                    Self::Refused(detail) | Self::InvalidData(detail) | Self::Missing(detail)
                    | Self::Conflict(detail) | Self::Busy(detail) | Self::Denied(detail)
                    | Self::Unavailable(detail) | Self::TimedOut(detail) | Self::Failure(detail)
                    | Self::Transport(_, detail) => detail.fmt(formatter),
                    $(Self::$variant(error) => error.fmt(formatter),)*
                }
            }
        }

        impl std::error::Error for $name {
            fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
                match self {
                    Self::Io(error) => Some(error),
                    $(Self::$variant(error) => Some(error),)*
                    _ => self.get_ref().map(|error| error as &(dyn std::error::Error + 'static)),
                }
            }
        }

        impl From<std::io::Error> for $name {
            fn from(error: std::io::Error) -> Self {
                Self::Io(error)
            }
        }

        impl From<std::io::ErrorKind> for $name {
            fn from(kind: std::io::ErrorKind) -> Self {
                Self::Io(kind.into())
            }
        }

        impl From<$name> for std::io::Error {
            fn from(error: $name) -> Self {
                let kind = error.kind();
                match error {
                    $name::Io(error) => error,
                    $name::Refused(detail) | $name::InvalidData(detail) | $name::Missing(detail)
                    | $name::Conflict(detail) | $name::Busy(detail) | $name::Denied(detail)
                    | $name::Unavailable(detail) | $name::TimedOut(detail) | $name::Failure(detail)
                    | $name::Transport(_, detail) => Self::new(kind, detail),
                    $($name::$variant(error) => error.into(),)*
                }
            }
        }

        $(impl From<$source> for $name {
            fn from(error: $source) -> Self {
                Self::$variant(error)
            }
        })*
    };
}
