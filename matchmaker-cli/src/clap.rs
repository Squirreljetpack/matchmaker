use clap::{ArgAction, Parser, Subcommand, ValueEnum};
use std::{ffi::OsString, path::PathBuf};

pub static LIBRARY_FULL: &str = "matchmaker";
pub static BINARY_SHORT: &str = "mm";

/// Built-in documentation topics rendered by `mm --doc`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Doc {
    Options,
    Binds,
    Template,
    #[value(alias = "lua")]
    Execute,
    Other,
    Pager,
    Image,
}

impl Doc {
    pub fn text(self) -> &'static str {
        match self {
            Doc::Options => include_str!("../assets/docs/options.md"),
            Doc::Binds => include_str!("../assets/docs/binds.md"),
            Doc::Template => include_str!("../assets/docs/template.md"),
            Doc::Execute => include_str!("../assets/docs/execute.md"),
            Doc::Other => include_str!("../assets/docs/other.md"),
            Doc::Pager => include_str!("../assets/docs/pager.md"),
            Doc::Image => include_str!("../assets/docs/image.md"),
        }
    }
}

#[derive(Debug, Parser, Default, Clone)]
#[command(
    disable_help_flag = true,
    disable_help_subcommand = true,
    arg(
        clap::Arg::new("help")
            .long("help")
            .action(ArgAction::Help)
            .global(true)
    )
)]
#[command(name = "mm", version)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Command>,

    /// Paths without a toml extension refer
    /// to a preset.
    #[arg(long, short, value_name = "PATH")]
    pub r#override: Vec<PathBuf>,

    /// Run in fullscreen
    #[arg(short = 'F')]
    pub fullscreen: bool,

    #[arg(long)]
    pub test_keys: bool,

    /// Print the last key pressed in the last `mm` run.
    #[arg(long)]
    pub last_key: bool,

    /// Force the default command to run.
    #[arg(long)]
    pub no_read: bool,

    /// Context lines rolled into each item.
    #[arg(short = 'C', value_name = "N", default_value_t = 0)]
    pub context: u16,

    /// args passed to the populating command.
    #[arg(last = true)]
    pub args: Vec<OsString>,

    /// Reduce the verbosity level.
    #[clap(short, conflicts_with("verbose"), action = ArgAction::Count, global = true)]
    pub quiet: u8,
    /// Increase the verbosity level.
    #[clap(short, conflicts_with("quiet"), action = ArgAction::Count, global = true)]
    pub verbose: u8,

    /// Test a preset (see `mm --doc other`).
    #[arg(long, value_name = "N@ALIAS | N-M | N:TEMPLATE | TEMPLATE", num_args = 0..=1, default_missing_value = "")]
    pub list: Option<String>,

    /// Display built-in documentation.
    #[arg(long, short, value_name = "DOC", value_enum)]
    pub doc: Option<Doc>,
}

#[derive(Subcommand, Debug, Clone, PartialEq, Eq)]
pub enum ConfigCmd {
    /// Show resolved configuration paths.
    Paths,
    /// Write default templates (TTY) or print resolved config (piped).
    Dump,
    /// Validate config.toml and pager.toml.
    Check,
}

// Standalone modes invoked at subcommand position (`mm <COMMAND> ...`).
#[derive(Subcommand, Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Inspect, validate, or dump configuration files.
    Config {
        #[command(subcommand)]
        cmd: Option<ConfigCmd>,
    },

    /// List, download, or resolve presets.
    #[command(arg_required_else_help = true)]
    Preset {
        /// Print the path of this preset.
        #[arg(value_name = "NAME", conflicts_with_all = ["list", "download"])]
        name: Option<String>,
        /// List installed presets.
        #[arg(long, conflicts_with = "download")]
        list: bool,
        /// Download all presets from GitHub, or a specific subfolder / preset file.
        #[arg(long, value_name = "FOLDER", num_args = 0..=1, default_missing_value = "")]
        download: Option<String>,
    },

    /// Print the token for an image for use with the preview image protocol.
    Image {
        #[arg(value_name = "PATH")]
        path: PathBuf,
        /// The trailing arguments are the image's options.
        #[arg(value_name = "OPTION")]
        options: Vec<String>,
    },

    /// built-in pager (see `mm --doc pager`)
    #[command(disable_help_flag = true)]
    Pager {
        #[arg(
            trailing_var_arg = true,
            allow_hyphen_values = true,
            value_name = "ARGS"
        )]
        args: Vec<OsString>,
    },
}

/// Whether `arg` names the long option `flag`, with or without an attached
/// `=value`.
fn is_opt(arg: &str, flag: &str) -> bool {
    arg.strip_prefix(flag)
        .is_some_and(|value| value.is_empty() || value.starts_with('='))
}

impl Cli {
    const SUBCOMMANDS: &[&str] = &["pager", "image", "preset", "config"];

    /// Separate `mm` clap flags from inline `config_args` overrides.
    fn partition_clap_args(args: Vec<OsString>) -> (Vec<OsString>, Vec<OsString>) {
        let mut clap_args = Vec::new();
        let mut rest = Vec::new();
        let mut seen_positional = false;

        let mut iter = args.iter().peekable();
        while let Some(arg) = iter.next() {
            let s = arg.to_string_lossy();

            // Check end of options
            if s == "--" {
                clap_args.push(arg.clone());
                clap_args.extend(iter.cloned());
                break;
            }

            // `--doc` exits without running the matcher: clap parses the
            // entire command line, so nothing after it is an inline override.
            if is_opt(&s, "--doc") {
                return (args, Vec::new());
            }

            macro_rules! try_parse {
                ($name:literal, $prefix:expr) => {{
                    let long_opt = concat!($prefix, $name);

                    if is_opt(&s, long_opt) {
                        clap_args.push(arg.clone());
                        if s == long_opt
                            && iter
                                .peek()
                                .is_some_and(|next| !next.to_string_lossy().starts_with('-'))
                            && let Some(value) = iter.next()
                        {
                            clap_args.push(value.clone());
                        }
                        continue;
                    }
                }};
            }

            // `--list` takes its mode as an optional value; clap defaults a
            // missing one.
            try_parse!("list", "--");

            // Options with values
            try_parse!("verbosity", "--");
            try_parse!("override", "--");
            try_parse!("o", "-");
            try_parse!("d", "-");
            try_parse!("C", "-");

            // Flags
            if [
                "--test-keys",
                "--last-key",
                "--no-read",
                "--help",
                "--version",
                "-V",
                "-F",
            ]
            .contains(&s.as_ref())
                || s.strip_prefix('-')
                    .is_some_and(|x| x.chars().all(|c| c == 'v') || x.chars().all(|c| c == 'q'))
            {
                clap_args.push(arg.clone());
                continue;
            }

            // The first non-flag word selects a subcommand when it names one.
            if !seen_positional {
                seen_positional = true;
                if s == "pager" {
                    // The pager parses its own options (`-C`, `-h`, `+OFFSET`,
                    // `--`), so everything after the name is forwarded verbatim.
                    clap_args.push(arg.clone());
                    return (clap_args, iter.cloned().collect());
                }
                if Self::SUBCOMMANDS.contains(&s.as_ref()) {
                    // `image` and `preset` are parsed entirely by clap: their
                    // positional words are not config overrides.
                    return (args, Vec::new());
                }
            }

            // Anything else belongs to inline config overrides.
            rest.push(arg.clone());
        }

        (clap_args, rest)
    }

    pub fn get_partitioned_args() -> (Self, Vec<OsString>) {
        use std::env;

        // Grab all args from the environment
        let args: Vec<std::ffi::OsString> = env::args_os().collect();
        let prog_name = args.first().cloned().unwrap_or_else(|| "prog".into());

        // Partition the args, skipping the program name
        let (mut clap_args, rest_os) =
            Self::partition_clap_args(args.into_iter().skip(1).collect());

        clap_args.insert(0, prog_name);

        // Parse the Clap args
        let cli = Cli::parse_from(clap_args);

        (cli, rest_os)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn partition(args: &[&str]) -> (Vec<String>, Vec<String>) {
        // `partition_clap_args` receives argv without the program name.
        let args: Vec<OsString> = args.iter().map(Into::into).collect();
        let (clap_args, rest) = Cli::partition_clap_args(args);
        (
            clap_args
                .into_iter()
                .map(|s| s.to_string_lossy().into_owned())
                .collect(),
            rest.into_iter()
                .map(|s| s.to_string_lossy().into_owned())
                .collect(),
        )
    }

    #[test]
    fn pager_subcommand_owns_the_rest_of_the_command_line() {
        let (clap_args, rest) = partition(&["-q", "pager", "-C", "5", "+120", "--", "file.rs"]);
        assert_eq!(clap_args, vec!["-q", "pager"]);
        assert_eq!(rest, vec!["-C", "5", "+120", "--", "file.rs"]);

        let (clap_args, rest) = partition(&["pager", "-h"]);
        assert_eq!(clap_args, vec!["pager"]);
        assert_eq!(rest, vec!["-h"]);
    }

    #[test]
    fn pager_subcommand_reaches_clap() {
        let (clap_args, rest) = partition(&["-q", "pager", "-C", "5", "+120", "--", "-file.rs"]);
        let mut argv = vec![OsString::from("mm")];
        argv.extend(clap_args.into_iter().map(OsString::from));
        let cli = Cli::try_parse_from(argv).unwrap();
        assert!(matches!(cli.command, Some(Command::Pager { .. })));
        assert_eq!(cli.quiet, 1);
        assert_eq!(rest, vec!["-C", "5", "+120", "--", "-file.rs"]);
    }

    #[test]
    fn doc_is_a_value_enum() {
        let cli = Cli::try_parse_from(["mm", "--doc", "options"]).unwrap();
        assert_eq!(cli.doc, Some(Doc::Options));
        let cli = Cli::try_parse_from(["mm", "--doc=lua"]).unwrap();
        assert_eq!(cli.doc, Some(Doc::Execute));
        assert!(Cli::try_parse_from(["mm", "--doc", "nope"]).is_err());
    }

    #[test]
    fn subcommands_hand_everything_to_clap() {
        for args in [
            &["image", "pic.png", "hfit=fill:16"][..],
            &["preset", "--list", "x.toml"][..],
            &["-q", "preset", "foo"][..],
        ] {
            let (clap_args, rest) = partition(args);
            assert_eq!(clap_args, args, "args {args:?}");
            assert!(rest.is_empty(), "args {args:?}");
        }
    }

    #[test]
    fn preset_forms() {
        let cli = Cli::try_parse_from(["mm", "preset", "foo"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Command::Preset {
                name: Some(_),
                list: false,
                download: None
            })
        ));

        let cli = Cli::try_parse_from(["mm", "preset", "--list"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Command::Preset { list: true, .. })
        ));

        let cli = Cli::try_parse_from(["mm", "preset", "--download"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Command::Preset {
                download: Some(ref folder),
                ..
            }) if folder.is_empty()
        ));

        let cli = Cli::try_parse_from(["mm", "preset", "--download=git"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Command::Preset {
                download: Some(ref folder),
                ..
            }) if folder == "git"
        ));

        // `-q` is global: it applies to the preset subcommand either way.
        let cli = Cli::try_parse_from(["mm", "preset", "-q", "foo"]).unwrap();
        assert_eq!(cli.quiet, 1);

        // A bare `mm preset` asks for one of the three forms.
        assert!(Cli::try_parse_from(["mm", "preset"]).is_err());
    }

    #[test]
    fn image_subcommand_takes_its_path_and_options() {
        let cli = Cli::try_parse_from(["mm", "image", "--", "-pic.png", "hfit=fill:16"]).unwrap();
        match cli.command {
            Some(Command::Image { path, options }) => {
                assert_eq!(path, PathBuf::from("-pic.png"));
                assert_eq!(options, vec!["hfit=fill:16"]);
            }
            other => panic!("unexpected command: {other:?}"),
        }
    }

    #[test]
    fn list_takes_its_mode_from_the_next_word() {
        let (clap_args, rest) = partition(&["--list", "0@toggle", "mm.theme=fzf"]);
        assert_eq!(clap_args, vec!["--list", "0@toggle"]);
        assert_eq!(rest, vec!["mm.theme=fzf"]);

        // A flag-like word is not the mode, so the flag keeps its own value.
        let (clap_args, rest) = partition(&["--list", "-o", "c.toml"]);
        assert_eq!(clap_args, vec!["--list", "-o", "c.toml"]);
        assert_eq!(rest, Vec::<&str>::new());

        // An empty mode keeps the following words as inline overrides.
        let (clap_args, rest) = partition(&["--list", "", "mm.theme=fzf"]);
        assert_eq!(clap_args, vec!["--list", ""]);
        assert_eq!(rest, vec!["mm.theme=fzf"]);

        let (clap_args, rest) = partition(&["-o", "p.toml", "--list=0@toggle", "mm.theme=fzf"]);
        assert_eq!(clap_args, vec!["-o", "p.toml", "--list=0@toggle"]);
        assert_eq!(rest, vec!["mm.theme=fzf"]);
    }

    #[test]
    fn matcher_args_still_partition() {
        let (clap_args, rest) = partition(&["-o", "c.toml", "binds.quit=q", "echo", "hi"]);
        assert_eq!(clap_args, vec!["-o", "c.toml"]);
        assert_eq!(rest, vec!["binds.quit=q", "echo", "hi"]);
    }

    #[test]
    fn end_of_options_is_respected() {
        let (clap_args, rest) = partition(&["--", "echo", "download"]);
        assert_eq!(clap_args, vec!["--", "echo", "download"]);
        assert!(rest.is_empty());
    }
}
