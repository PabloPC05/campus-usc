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

/// El nombre del paquete: la carpeta que va dentro del archivo y el archivo mismo.
///
/// Se llamaba `campus-usc-mcp`, que era el nombre inventado para los paquetes de escritorio de #38 y
/// #41 —que no están en este repositorio—. El paquete lleva más de un binario desde que el workspace
/// se consolidó, así que se llama como el producto (`campus-usc`) y los ejecutables de dentro
/// conservan su nombre real de Cargo. Nada se ha publicado todavía, así que no hay artefacto
/// instalado que se quede con el nombre viejo.
pub(crate) const PAQUETE: &str = "campus-usc";

/// Qué es un binario dentro del paquete. Manda en lo que se le puede pedir al comprobarlo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Papel {
    /// El servidor MCP por stdio: es el que tiene contrato de protocolo.
    Servidor,
    /// La CLI de fuentes públicas: contesta por argumentos, no por JSON-RPC.
    Fuentes,
}

impl Papel {
    /// El identificador que va en el manifiesto.
    #[must_use]
    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::Servidor => "servidor-mcp",
            Self::Fuentes => "cli-fuentes",
        }
    }
}

/// Un binario que viaja dentro del artefacto, con su nombre real de Cargo.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Binario {
    /// El nombre del ejecutable tal y como lo produce Cargo, sin `.exe`.
    pub nombre: &'static str,
    /// Qué papel cumple en el paquete.
    pub papel: Papel,
    /// Una frase para el LEEME y el manifiesto.
    pub descripcion: &'static str,
}

/// Los binarios del paquete, en el orden en que se escriben dentro del archivo.
///
/// Son los del workspace consolidado que se reparten: el servidor MCP y la CLI de fuentes públicas.
/// El nombre es el de Cargo, sin renombrar: lo que se compila es lo que se entrega y lo que se
/// documenta. `campus-usc-ui` no está aquí, y el motivo está en [`FUERA_DEL_PAQUETE`].
pub(crate) const BINARIOS: [Binario; 2] = [
    Binario {
        nombre: "campus-mcp-rs",
        papel: Papel::Servidor,
        descripcion: "el servidor MCP por stdio: las cuatro herramientas de solo lectura del piloto",
    },
    Binario {
        nombre: "campus-fuentes",
        papel: Papel::Fuentes,
        descripcion: "la CLI de fuentes públicas: inventario, iCalendar, catálogo, planes, horarios, \
                      exámenes y búsqueda en páginas guardadas",
    },
];

/// Un binario que se queda fuera del paquete, con el motivo escrito.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Excluido {
    /// El nombre del ejecutable que no viaja.
    pub nombre: &'static str,
    /// Por qué no viaja. Se imprime en el LEEME, en el manifiesto y en el error de `empaquetar`.
    pub motivo: &'static str,
}

/// Lo que **no** lleva el paquete, declarado para poder probarlo.
pub(crate) const FUERA_DEL_PAQUETE: [Excluido; 1] = [Excluido {
    nombre: "campus-usc-ui",
    motivo: "la ventana no se reparte todavía: abre una ventana, no habla por stdio y no entra en \
             el contrato que este artefacto verifica; además, sin firma ni notarización un paquete \
             de escritorio no es algo que se pueda entregar (docs/MIGRATION-PRIORITIES.md)",
}];

/// El binario declarado con ese nombre de Cargo, si está en el paquete.
#[must_use]
pub(crate) fn binario_por_nombre(nombre: &str) -> Option<Binario> {
    BINARIOS
        .iter()
        .copied()
        .find(|binario| binario.nombre == nombre)
}

/// El binario excluido con ese nombre, si es uno de los que se quedan fuera.
#[must_use]
pub(crate) fn excluido_por_nombre(nombre: &str) -> Option<Excluido> {
    FUERA_DEL_PAQUETE
        .iter()
        .copied()
        .find(|excluido| excluido.nombre == nombre)
}

impl Destino {
    /// El nombre del ejecutable de un binario, con `.exe` donde toca.
    #[must_use]
    pub(crate) fn ejecutable(self, binario: Binario) -> String {
        match self.formato {
            Formato::Zip => format!("{}.exe", binario.nombre),
            Formato::Tar => binario.nombre.to_owned(),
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
        format!("{PAQUETE}-{version}-{}", self.id)
    }

    /// El nombre del archivo: `campus-usc-<versión>-<destino>.<ext>`.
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
        let servidor = binario_por_nombre("campus-mcp-rs").expect("servidor");
        assert_eq!(macos.ejecutable(servidor), "campus-mcp-rs");
        assert_eq!(macos.archivo("0.1.0"), "campus-usc-0.1.0-macos-arm64.tar");
        let windows = buscar("windows-x64").expect("windows-x64");
        assert_eq!(windows.ejecutable(servidor), "campus-mcp-rs.exe");
        assert_eq!(windows.archivo("0.1.0"), "campus-usc-0.1.0-windows-x64.zip");
        assert_eq!(windows.instalador(), "instalar.ps1");
        assert_eq!(macos.instalador(), "instalar.sh");
    }

    /// Lo que se pidió alinear: el paquete lleva los binarios del workspace consolidado con su
    /// nombre real, y la ventana no va —dicho aquí y comprobado en `tests/marco.rs`—.
    #[test]
    fn el_paquete_lleva_los_binarios_reales_y_deja_fuera_la_ventana() {
        let nombres: Vec<&str> = BINARIOS.iter().map(|binario| binario.nombre).collect();
        assert_eq!(nombres, ["campus-mcp-rs", "campus-fuentes"]);
        assert_eq!(BINARIOS[0].papel, Papel::Servidor);
        assert_eq!(BINARIOS[1].papel, Papel::Fuentes);

        assert!(
            binario_por_nombre("campus-usc-ui").is_none(),
            "la ventana no viaja en el paquete"
        );
        let excluido =
            excluido_por_nombre("campus-usc-ui").expect("la ventana está declarada fuera");
        assert!(
            excluido.motivo.contains("ventana"),
            "el motivo tiene que decir qué es: {}",
            excluido.motivo
        );

        // Cada destino escribe los dos ejecutables con su nombre y su extensión, sin repetirse.
        for destino in DESTINOS {
            let mut nombres: Vec<String> = BINARIOS
                .iter()
                .map(|binario| destino.ejecutable(*binario))
                .collect();
            for nombre in &nombres {
                assert!(
                    excluido_por_nombre(nombre.trim_end_matches(".exe")).is_none(),
                    "{nombre} no puede viajar"
                );
            }
            let cuantos = nombres.len();
            nombres.sort_unstable();
            nombres.dedup();
            assert_eq!(nombres.len(), cuantos, "{} repite un binario", destino.id);
        }
    }

    #[test]
    fn el_nombre_del_archivo_cabe_en_una_cabecera_ustar() {
        // la cabecera ustar admite 100 bytes de nombre; el de dentro del tar es el más largo.
        for destino in DESTINOS {
            for binario in BINARIOS {
                let largo = format!("{}/{}", destino.base("0.11.0"), destino.ejecutable(binario));
                assert!(largo.len() <= 100, "«{largo}» no cabe");
            }
            let largo = format!("{}/artefacto.json", destino.base("0.11.0"));
            assert!(largo.len() <= 100, "«{largo}» no cabe");
        }
    }
}
