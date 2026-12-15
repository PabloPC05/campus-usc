//! La tabla de destinos: una sola lista de sistemas, arquitecturas y runners.
//!
//! Los identificadores, las plataformas y las máquinas son los mismos que ya usan los paquetes de
//! escritorio del repositorio (`packaging/chatgpt/plataformas.json` en #38 y
//! `packaging/motor/targets.py` en #41): `macos-arm64`, `macos-x64`, `windows-x64`,
//! `windows-arm64`, `linux-x64`, `linux-arm64`. Lo que se añade aquí es el **triple de Rust** y la
//! etiqueta del runner que compila cada uno en su propio sistema, sin compilación cruzada.
//!
//! `cliente_documentado` no habla del binario: habla de si el fabricante del cliente documenta que
//! su aplicación de escritorio cargue un servidor MCP local en ese destino. Un binario que arranca
//! no es un cliente que lo carga, y las dos cosas no se mezclan en ningún informe.

/// El formato de archivo del artefacto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Formato {
    /// `.tar` sin comprimir: macOS y Linux, donde `tar` siempre está.
    Tar,
    /// `.zip` sin comprimir: Windows, donde `Expand-Archive` y el Explorador lo abren.
    Zip,
}

impl Formato {
    /// La extensión, sin punto.
    #[must_use]
    pub(crate) fn extension(self) -> &'static str {
        match self {
            Self::Tar => "tar",
            Self::Zip => "zip",
        }
    }
}

/// Un destino de distribución: un sistema y una arquitectura concretos.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Destino {
    /// Identificador, compartido con los paquetes de escritorio.
    pub id: &'static str,
    /// El triple de Rust con el que se compila.
    pub triple: &'static str,
    /// La plataforma tal y como la nombra Node (`process.platform`), que es la que entiende el
    /// manifiesto `.mcpb` y la que usa `plataformas.json`.
    pub plataforma: &'static str,
    /// La arquitectura tal y como la nombra Node (`arm64`, `x86_64`).
    pub maquina: &'static str,
    /// Qué sistema hace falta, en una frase que se pueda leer en un LEEME.
    pub sistema: &'static str,
    /// El formato del archivo.
    pub formato: Formato,
    /// La etiqueta del runner de GitHub Actions que compila este destino de forma nativa.
    pub runner: &'static str,
    /// Si el fabricante del cliente de escritorio documenta cargar un servidor local aquí.
    pub cliente_documentado: bool,
    /// Lo que hay que saber y no cabe en una columna.
    pub nota: &'static str,
}

/// Los seis destinos, en el orden en que se listan.
pub(crate) const DESTINOS: [Destino; 6] = [
    Destino {
        id: "macos-arm64",
        triple: "aarch64-apple-darwin",
        plataforma: "darwin",
        maquina: "arm64",
        sistema: "macOS 13 o superior (Apple Silicon)",
        formato: Formato::Tar,
        runner: "macos-latest",
        cliente_documentado: true,
        nota: "Claude Desktop y ChatGPT Desktop documentan macOS; el binario es de esta arquitectura.",
    },
    Destino {
        id: "macos-x64",
        triple: "x86_64-apple-darwin",
        plataforma: "darwin",
        maquina: "x86_64",
        sistema: "macOS 13 o superior (Intel)",
        formato: Formato::Tar,
        runner: "macos-15-intel",
        cliente_documentado: true,
        nota: "El motor Python no puede resolver sus ruedas aquí (#41): el binario nativo es la vía que cubre Intel.",
    },
    Destino {
        id: "windows-x64",
        triple: "x86_64-pc-windows-msvc",
        plataforma: "win32",
        maquina: "x86_64",
        sistema: "Windows 10 o posterior (x64)",
        formato: Formato::Zip,
        runner: "windows-latest",
        cliente_documentado: true,
        nota: "Claude Desktop y ChatGPT Desktop documentan Windows x64.",
    },
    Destino {
        id: "windows-arm64",
        triple: "aarch64-pc-windows-msvc",
        plataforma: "win32",
        maquina: "arm64",
        sistema: "Windows 11 ARM64",
        formato: Formato::Zip,
        runner: "windows-11-arm",
        cliente_documentado: false,
        nota: "Hay aplicación ARM64 de los dos clientes, pero ninguno documenta extensiones locales en ARM64: se construye y se prueba, no se promete.",
    },
    Destino {
        id: "linux-x64",
        triple: "x86_64-unknown-linux-gnu",
        plataforma: "linux",
        maquina: "x86_64",
        sistema: "Linux x86_64 con glibc (Ubuntu 24.04 o posterior)",
        formato: Formato::Tar,
        runner: "ubuntu-latest",
        cliente_documentado: false,
        nota: "Claude Desktop para Linux está en beta y no documenta `.mcpb`; el escritorio de ChatGPT en Linux está en preview.",
    },
    Destino {
        id: "linux-arm64",
        triple: "aarch64-unknown-linux-gnu",
        plataforma: "linux",
        maquina: "arm64",
        sistema: "Linux ARM64 con glibc (Ubuntu 24.04 o posterior)",
        formato: Formato::Tar,
        runner: "ubuntu-24.04-arm",
        cliente_documentado: false,
        nota: "Igual que linux-x64: el binario se construye y se prueba; el cliente es otra pregunta.",
    },
];

/// El nombre del binario dentro del artefacto.
///
/// En Cargo se llama `campus-mcp-rs`. En el artefacto se llama `campus-usc-mcp` porque es el nombre
/// que ya declaran los paquetes de escritorio: `${PLUGIN_ROOT}/bin/campus-usc-mcp` en
/// `packaging/chatgpt/plataformas.json` (#38) y el ejecutable que `packaging/claude/build.py`
/// copia a `server/bin/` con `--runtime native` (#41). Se copia, no se renombra el crate.
pub(crate) const NOMBRE_BINARIO: &str = "campus-usc-mcp";

impl Destino {
    /// El nombre del ejecutable, con `.exe` donde toca.
    #[must_use]
    pub(crate) fn ejecutable(self) -> String {
        match self.formato {
            Formato::Zip => format!("{NOMBRE_BINARIO}.exe"),
            Formato::Tar => NOMBRE_BINARIO.to_owned(),
        }
    }

    /// El nombre del instalador que viaja dentro del artefacto.
    #[must_use]
    pub(crate) fn instalador(self) -> &'static str {
        match self.formato {
            Formato::Zip => "instalar.ps1",
            Formato::Tar => "instalar.sh",
        }
    }

    /// El nombre de la carpeta que envuelve el artefacto y de su archivo.
    #[must_use]
    pub(crate) fn base(self, version: &str) -> String {
        format!("{NOMBRE_BINARIO}-{version}-{}", self.id)
    }

    /// El nombre del archivo: `campus-usc-mcp-<versión>-<destino>.<ext>`.
    #[must_use]
    pub(crate) fn archivo(self, version: &str) -> String {
        format!("{}.{}", self.base(version), self.formato.extension())
    }
}

/// Busca un destino por su identificador.
#[must_use]
pub(crate) fn buscar(id: &str) -> Option<Destino> {
    DESTINOS.iter().copied().find(|destino| destino.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn los_seis_destinos_estan_y_no_se_repiten() {
        assert_eq!(DESTINOS.len(), 6);
        let mut ids: Vec<&str> = DESTINOS.iter().map(|destino| destino.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), 6);
        for esperado in [
            "linux-arm64",
            "linux-x64",
            "macos-arm64",
            "macos-x64",
            "windows-arm64",
            "windows-x64",
        ] {
            assert!(buscar(esperado).is_some(), "falta {esperado}");
        }
    }

    #[test]
    fn cada_destino_tiene_un_runner_y_un_triple_distintos() {
        let mut runners: Vec<&str> = DESTINOS.iter().map(|destino| destino.runner).collect();
        runners.sort_unstable();
        runners.dedup();
        assert_eq!(runners.len(), 6, "un runner por destino, sin reutilizar");

        let mut triples: Vec<&str> = DESTINOS.iter().map(|destino| destino.triple).collect();
        triples.sort_unstable();
        triples.dedup();
        assert_eq!(triples.len(), 6);
    }

    #[test]
    fn el_nombre_del_archivo_y_del_ejecutable_cuadran() {
        let macos = buscar("macos-arm64").expect("macos-arm64");
        assert_eq!(macos.ejecutable(), "campus-usc-mcp");
        assert_eq!(
            macos.archivo("0.1.0"),
            "campus-usc-mcp-0.1.0-macos-arm64.tar"
        );
        let windows = buscar("windows-x64").expect("windows-x64");
        assert_eq!(windows.ejecutable(), "campus-usc-mcp.exe");
        assert_eq!(
            windows.archivo("0.1.0"),
            "campus-usc-mcp-0.1.0-windows-x64.zip"
        );
        assert_eq!(windows.instalador(), "instalar.ps1");
        assert_eq!(macos.instalador(), "instalar.sh");
    }

    #[test]
    fn el_nombre_del_archivo_cabe_en_una_cabecera_ustar() {
        // la cabecera ustar admite 100 bytes de nombre; el de dentro del tar es el más largo.
        for destino in DESTINOS {
            let largo = format!("{}/artefacto.json", destino.base("0.11.0"));
            assert!(largo.len() <= 100, "«{largo}» no cabe");
        }
    }
}
