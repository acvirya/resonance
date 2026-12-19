mod protocol;
mod store;

pub(crate) use store::install;

type Result<T> = std::result::Result<T, String>;

fn err(error: impl std::fmt::Display) -> String {
    error.to_string()
}
