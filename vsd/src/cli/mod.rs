mod decrypt;
mod extract;
mod merge;
mod save;

#[cfg(feature = "license")]
mod license;

pub use decrypt::Decrypt;
pub use extract::Extract;
use log::LevelFilter;
pub use merge::Merge;
pub use save::Save;

#[cfg(feature = "license")]
pub use license::License;

use crate::{error::Result, logger::Logger};
use clap::{ArgAction, ColorChoice, Parser, Subcommand};

#[derive(Debug, Clone, Subcommand)]
pub enum Commands {
    Decrypt(Decrypt),
    Extract(Extract),
    #[cfg(feature = "license")]
    License(License),
    Merge(Merge),
    Save(Box<Save>),
}

#[derive(Debug, Clone, Parser)]
#[command(
    about,
    author = "clitic <clitic21@gmail.com>",
    version,
    long_version = concat!(
        env!("CARGO_PKG_VERSION"), "\n\n",
        "Enabled Features:\n",
        "license: ", cfg!(feature = "license"), "\n",
        "rustls-tls: ", cfg!(feature = "rustls-tls"), "\n",
        "native-tls: ", cfg!(feature = "native-tls"), "\n",
        "native-tls-vendored: ", cfg!(feature = "native-tls-vendored"),
    ),
)]
pub struct Args {
    #[command(subcommand)]
    pub command: Commands,

    /// Enable colored output.
    #[arg(long, global = true, help_heading = "Global Options", default_value_t = ColorChoice::Auto)]
    pub color: ColorChoice,

    /// Disable all output except errors.
    #[arg(
        short,
        long,
        global = true,
        help_heading = "Global Options",
        conflicts_with = "verbose"
    )]
    quiet: bool,

    /// Enable more detailed logging. Use -v (debug) or -vv (trace).
    #[arg(short, long, global = true, help_heading = "Global Options", action = ArgAction::Count)]
    verbose: u8,
}

impl Args {
    pub async fn execute(self) -> Result<()> {
        let level = if self.quiet {
            LevelFilter::Error
        } else {
            match self.verbose {
                0 => LevelFilter::Info,
                1 => LevelFilter::Debug,
                _ => LevelFilter::Trace,
            }
        };

        log::set_logger(&Logger)
            .map(|()| log::set_max_level(level))
            .expect("Failed to initialize logger.");

        match self.color {
            ColorChoice::Always => colored::control::set_override(true),
            ColorChoice::Never => colored::control::set_override(false),
            _ => (),
        }

        let mut symbols = requestty::symbols::UNICODE;
        symbols.completed = '•';
        symbols.cross = 'x';
        requestty::symbols::set(symbols);

        match self.command {
            Commands::Decrypt(args) => args.execute().await?,
            Commands::Extract(args) => args.execute().await?,
            #[cfg(feature = "license")]
            Commands::License(args) => args.execute().await?,
            Commands::Merge(args) => args.execute().await?,
            Commands::Save(args) => args.execute().await?,
        }

        Ok(())
    }
}
