use std::path::{Path, PathBuf};

use clap::Parser;

use crate::headers;

pub const DEFAULT_HOST: &str = "127.0.0.1";
pub const DEFAULT_PORT: u16 = 7317;
pub const LOG_PREFIX: &str = "bekernel";
pub const SITE_BESIDE_PROGRAM: &str = "site";
pub const LAYERS_BESIDE_PROGRAM: &str = "layers";

#[derive(Debug, Clone, Parser)]
#[command(name = "bekernel-server", version, about = "Backend of the bekernel desktop")]
pub struct Cli {
    #[arg(long, default_value = DEFAULT_HOST, value_parser = parse_loopback_host, help = "Loopback address of the backend")]
    pub host: String,
    #[arg(
        long,
        default_value_t = DEFAULT_PORT,
        help = "TCP port of the backend. The value 0 selects a free port"
    )]
    pub port: u16,
    #[arg(long, help = "Directory of the web page. The default is the directory 'site' next to the program")]
    pub site: Option<PathBuf>,
    #[arg(
        long,
        help = "Directory of the desktop image. The default is the directory 'layers' next to the program"
    )]
    pub layers: Option<PathBuf>,
}

#[must_use]
pub fn chosen_or_beside(chosen: Option<PathBuf>, program: &Path, name: &str) -> PathBuf {
    chosen.unwrap_or_else(|| program.with_file_name(name))
}

fn parse_loopback_host(value: &str) -> Result<String, String> {
    if headers::is_loopback_host(value) {
        Ok(value.to_owned())
    } else {
        Err(format!("{value} is not supported, use 127.0.0.1, ::1, or localhost"))
    }
}

#[must_use]
pub fn announce_line(host: &str, port: u16) -> String {
    if host.contains(':') {
        format!("{LOG_PREFIX}: http://[{host}]:{port}/")
    } else {
        format!("{LOG_PREFIX}: http://{host}:{port}/")
    }
}

#[cfg(test)]
mod tests {
    use clap::error::ErrorKind;

    use super::*;

    fn parse(arguments: &[&str]) -> Result<Cli, clap::Error> {
        Cli::try_parse_from(["bekernel-server"].into_iter().chain(arguments.iter().copied()))
    }

    #[test]
    fn defaults_apply_when_only_the_directories_are_given() {
        let cli = parse(&["--site", "dist", "--layers", "layers"]).unwrap();
        assert_eq!(cli.host, "127.0.0.1");
        assert_eq!(cli.port, 7317);
        assert_eq!(cli.site, Some(PathBuf::from("dist")));
        assert_eq!(cli.layers, Some(PathBuf::from("layers")));
    }

    #[test]
    fn loopback_hosts_are_accepted() {
        for host in ["127.0.0.1", "::1", "localhost"] {
            let cli = parse(&["--host", host, "--site", "s", "--layers", "l"]).unwrap();
            assert_eq!(cli.host, host);
        }
    }

    #[test]
    fn non_loopback_hosts_are_usage_errors() {
        for host in ["0.0.0.0", "192.168.1.5", "example.com", "[::1]", "::", "127.0.0.2"] {
            let error = parse(&["--host", host, "--site", "s", "--layers", "l"]).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::ValueValidation, "{host}");
            assert_eq!(error.exit_code(), 2, "{host}");
        }
    }

    #[test]
    fn a_directory_that_was_not_chosen_is_the_one_beside_the_program() {
        let cli = parse(&["--site", "dist"]).unwrap();
        let program = Path::new("/opt/bekernel/bekernel-server");
        assert_eq!(chosen_or_beside(cli.site, program, SITE_BESIDE_PROGRAM), PathBuf::from("dist"));
        assert_eq!(
            chosen_or_beside(cli.layers, program, LAYERS_BESIDE_PROGRAM),
            PathBuf::from("/opt/bekernel/layers")
        );
    }

    #[test]
    fn port_must_be_between_zero_and_sixty_five_thousand_five_hundred_thirty_five() {
        for port in ["65536", "-1", "http", ""] {
            let error = parse(&["--port", port, "--site", "s", "--layers", "l"]).unwrap_err();
            assert_eq!(error.exit_code(), 2, "{port}");
        }
        let cli = parse(&["--port", "65535", "--site", "s", "--layers", "l"]).unwrap();
        assert_eq!(cli.port, 65535);
        assert_eq!(parse(&["--port", "0", "--site", "s", "--layers", "l"]).unwrap().port, 0);
    }

    #[test]
    fn unknown_options_are_usage_errors() {
        let error = parse(&["--site", "s", "--layers", "l", "--bogus"]).unwrap_err();
        assert_eq!(error.exit_code(), 2);
    }

    #[test]
    fn announce_line_brackets_ipv6_hosts_only() {
        assert_eq!(announce_line("127.0.0.1", 7317), "bekernel: http://127.0.0.1:7317/");
        assert_eq!(announce_line("localhost", 80), "bekernel: http://localhost:80/");
        assert_eq!(announce_line("::1", 7317), "bekernel: http://[::1]:7317/");
    }
}
