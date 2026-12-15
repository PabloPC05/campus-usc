//! Las plantillas que viajan dentro del artefacto, con sus huecos rellenos al empaquetar.
//!
//! Están en `plantillas/` y se compilan dentro del binario con `include_str!`: un artefacto no
//! depende de que exista el repositorio donde se construyó.
//!
//! Las plantillas hablan de los **dos** componentes —el MCP con su CLI y la ventana— y solo del
//! sistema de su artefacto: la de un `.tar` no manda `Expand-Archive` y la de un `.zip` no manda
//! `tar -xf`.
//!
//! La de `cliente/LEEME-cliente.md` es aparte porque habla de otra cosa: de los documentos de
//! cliente y del paquete `.mcpb`, no de cómo se instala un binario.

use crate::cliente;
use crate::destinos::{Destino, Formato, NOMBRE_BINARIO, NOMBRE_MCP, NOMBRE_UI};
use crate::manifiesto::{Componente, Datos};

/// El LEEME que se lee al descomprimir.
pub(crate) const LEEME: &str = include_str!("../plantillas/LEEME.md");
/// El LEEME de los documentos de cliente, que viaja en `cliente/`.
pub(crate) const LEEME_CLIENTE: &str = include_str!("../plantillas/LEEME-cliente.md");
/// El instalador de macOS y Linux.
pub(crate) const INSTALAR_SH: &str = include_str!("../plantillas/instalar.sh");
/// El instalador de Windows.
pub(crate) const INSTALAR_PS1: &str = include_str!("../plantillas/instalar.ps1");

/// El nombre del producto: la carpeta de la raíz donde el instalador deja sus versiones.
pub(crate) const PRODUCTO: &str = NOMBRE_BINARIO;

/// Sustituye `{{CLAVE}}` por su valor.
///
/// No usa expresiones regulares ni un motor de plantillas: son unas pocas claves y una sustitución
/// de texto. Si una clave se queda sin sustituir, la prueba de las plantillas lo dice.
#[must_use]
pub(crate) fn sustituir(plantilla: &str, pares: &[(&str, &str)]) -> String {
    let mut texto = plantilla.to_owned();
    for (clave, valor) in pares {
        texto = texto.replace(&format!("{{{{{clave}}}}}"), valor);
    }
    texto
}

/// Los huecos comunes a todas las plantillas.
fn pares(datos: &Datos) -> Vec<(&'static str, String)> {
    vec![
        ("PRODUCTO", PRODUCTO.to_owned()),
        ("VERSION", datos.version.clone()),
        ("DESTINO", datos.destino.id.to_owned()),
        ("SISTEMA", datos.destino.sistema.to_owned()),
        ("TRIPLE", datos.destino.triple.to_owned()),
        ("PLATAFORMA", datos.destino.plataforma.to_owned()),
        ("MAQUINA", datos.destino.maquina.to_owned()),
        ("ARCHIVO", datos.destino.archivo(&datos.version)),
        ("CARPETA", datos.destino.base(&datos.version)),
        ("FECHA", crate::fechas::iso_dia(datos.epoch)),
        ("PROTOCOLO", crate::manifiesto::PROTOCOLO.to_owned()),
        ("FIRMA", datos.firma.clone()),
        ("NOTARIZACION", datos.notarizacion.clone()),
        // Los nombres y el recuento salen de la lista anunciada: sin lista, la frase no inventa un
        // número, dice que no hay ninguna.
        (
            "HERRAMIENTAS",
            if datos.herramientas.is_empty() {
                "ninguna".to_owned()
            } else {
                datos
                    .herramientas
                    .iter()
                    .map(|nombre| format!("`{nombre}`"))
                    .collect::<Vec<String>>()
                    .join(", ")
            },
        ),
        ("CUANTAS", datos.herramientas.len().to_string()),
        ("NOTA_CLIENTE", nota_de_cliente(datos.destino)),
        // Los documentos de cliente y el paquete que va al lado del artefacto: los nombres salen de
        // `cliente.rs`, que es quien los escribe, y aquí no se repiten escritos a mano.
        ("CLIENTE_MCP", cliente::MCP.to_owned()),
        ("CLIENTE_PLUGIN", cliente::PLUGIN.to_owned()),
        ("CLIENTE_MANIFEST", cliente::MANIFEST.to_owned()),
        ("CLIENTE_LEEME", cliente::LEEME.to_owned()),
        ("MCPB", cliente::nombre_mcpb(datos.destino, &datos.version)),
        (
            "MCPB_SUMA",
            format!(
                "{}.sha256",
                cliente::nombre_mcpb(datos.destino, &datos.version)
            ),
        ),
    ]
    .into_iter()
    .chain(componente_pares(
        "MCP",
        NOMBRE_MCP,
        &datos.mcp,
        datos.destino,
    ))
    .chain(componente_pares("UI", NOMBRE_UI, &datos.ui, datos.destino))
    .chain([
        // Los bloques de órdenes se construyen ya rellenos: si se dejaran con huecos dentro, el
        // orden de sustitución decidiría si salen bien, y eso es una trampa para el siguiente.
        ("INSTALAR", bloque_instalar(datos)),
        ("DESINSTALAR", bloque_desinstalar(datos)),
        ("RUTA", ruta_de_instalacion(datos.destino)),
        ("COMPROBAR", bloque_comprobar(datos)),
    ])
    .collect()
}

/// Los huecos de un componente, con el prefijo que le toca: `MCP_SHA256`, `UI_RUTA`…
fn componente_pares(
    prefijo: &'static str,
    nombre: &'static str,
    componente: &Componente,
    destino: Destino,
) -> Vec<(&'static str, String)> {
    // Las claves son estáticas porque el número de componentes es fijo; se resuelven aquí una vez.
    match prefijo {
        "MCP" => vec![
            ("MCP", nombre.to_owned()),
            ("MCP_FICHERO", destino.ejecutable_de(nombre)),
            ("MCP_RUTA", destino.ruta_componente(nombre)),
            ("MCP_SHA256", componente.sha256.clone()),
            ("MCP_BYTES", componente.bytes.to_string()),
            ("MCP_ARQUITECTURA", componente.arquitectura.clone()),
        ],
        _ => vec![
            ("UI", nombre.to_owned()),
            ("UI_FICHERO", destino.ejecutable_de(nombre)),
            ("UI_RUTA", destino.ruta_componente(nombre)),
            ("UI_SHA256", componente.sha256.clone()),
            ("UI_BYTES", componente.bytes.to_string()),
            ("UI_ARQUITECTURA", componente.arquitectura.clone()),
        ],
    }
}

/// Las órdenes de instalación del sistema al que va el artefacto, y solo las de ese sistema.
fn bloque_instalar(datos: &Datos) -> String {
    let archivo = datos.destino.archivo(&datos.version);
    let carpeta = datos.destino.base(&datos.version);
    match datos.destino.formato {
        Formato::Zip => format!(
            "```powershell\nExpand-Archive {archivo} .\ncd {carpeta}\n\
             powershell -ExecutionPolicy Bypass -File .\\instalar.ps1\n```\n\n\
             También se puede hacer a mano: los dos ejecutables de `bin\\` son el servidor y la \
             ventana; basta con copiarlos a donde quieras."
        ),
        Formato::Tar => format!(
            "```sh\ntar -xf {archivo}\ncd {carpeta}\n./instalar.sh\n```\n\n\
             También se puede hacer a mano: los dos ejecutables de `bin/` son el servidor y la \
             ventana; basta con copiarlos a donde quieras y darles permiso de ejecución \
             (`chmod 755`)."
        ),
    }
}

/// Las órdenes de desinstalación del sistema al que va el artefacto.
fn bloque_desinstalar(datos: &Datos) -> String {
    let carpeta = datos.destino.base(&datos.version);
    match datos.destino.formato {
        Formato::Zip => format!(
            "```powershell\ncd {carpeta}\n\
             powershell -ExecutionPolicy Bypass -File .\\instalar.ps1 -Desinstalar\n```"
        ),
        Formato::Tar => format!("```sh\ncd {carpeta}\n./instalar.sh --desinstalar\n```"),
    }
}

/// Dónde deja el instalador los dos binarios, con el nombre exacto de la variable de cada sistema.
fn ruta_de_instalacion(destino: Destino) -> String {
    match destino.formato {
        Formato::Zip => {
            format!("%LOCALAPPDATA%\\{PRODUCTO}\\<versión>\\<destino>\\bin\\  (`-Raiz` lo cambia)")
        }
        Formato::Tar => format!(
            "${{XDG_DATA_HOME:-$HOME/.local/share}}/{PRODUCTO}/<versión>/<destino>/bin/  \
             (`--raiz` lo cambia)"
        ),
    }
}

/// Cómo comprobar los hashes y los dos binarios, con las herramientas del sistema.
fn bloque_comprobar(datos: &Datos) -> String {
    let mcp = datos.destino.ruta_componente(NOMBRE_MCP);
    let ui = datos.destino.ruta_componente(NOMBRE_UI);
    match datos.destino.formato {
        Formato::Zip => format!(
            "```powershell\nGet-FileHash -Algorithm SHA256 .\\{mcp}\n\
             Get-FileHash -Algorithm SHA256 .\\{ui}\n\
             .\\{mcp} --version\n.\\{mcp} manifest\n.\\{mcp} doctor\n.\\{ui} --version\n```"
        ),
        Formato::Tar => format!(
            "```sh\nshasum -a 256 -c SHA256SUMS     # sha256sum -c SHA256SUMS en Linux\n\
             ./{mcp} --version\n./{mcp} manifest\n./{mcp} doctor\n./{ui} --version\n```"
        ),
    }
}

/// La nota honesta sobre el cliente para este destino: documentado o no, y con su motivo.
fn nota_de_cliente(destino: Destino) -> String {
    if destino.cliente_documentado {
        // La nota de cada destino ya acaba en punto: añadir otro daba «…documentan Windows x64..» en
        // el LEEME de los tres destinos documentados.
        format!(
            "Sobre el cliente: {} Aun así, este artefacto no se ha probado contra un cliente real.",
            destino.nota
        )
    } else {
        format!(
            "Sobre el cliente: {} Se construye y se prueba el binario; el cliente no se promete.",
            destino.nota
        )
    }
}

fn rellenar(plantilla: &str, datos: &Datos) -> String {
    let valores = pares(datos);
    let prestados: Vec<(&str, &str)> = valores
        .iter()
        .map(|(clave, valor)| (*clave, valor.as_str()))
        .collect();
    sustituir(plantilla, &prestados)
}

/// El LEEME del artefacto.
#[must_use]
pub(crate) fn leeme(datos: &Datos) -> String {
    rellenar(LEEME, datos)
}

/// El LEEME de los documentos de cliente, que viaja en `cliente/`.
#[must_use]
pub(crate) fn leeme_cliente(datos: &Datos) -> String {
    rellenar(LEEME_CLIENTE, datos)
}

/// El instalador del destino: `.sh` o `.ps1`, según el formato de su artefacto.
///
/// El formato sale del propio destino de los datos: no hay forma de pedir un `.ps1` para un
/// artefacto que viaja en `.tar` y quedarse con un instalador que no arranca.
#[must_use]
pub(crate) fn instalador(datos: &Datos) -> String {
    match datos.destino.formato {
        Formato::Zip => rellenar(INSTALAR_PS1, datos),
        Formato::Tar => rellenar(INSTALAR_SH, datos),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::destinos::buscar;

    fn componente(
        destino: Destino,
        nombre: &'static str,
        rol: &'static str,
        sha: &str,
    ) -> Componente {
        Componente {
            nombre,
            archivo: destino.ruta_componente(nombre),
            rol,
            sha256: sha.to_owned(),
            bytes: 10,
            arquitectura: "Mach-O arm64".to_owned(),
            modo: crate::manifiesto::MODO_EJECUTABLE,
        }
    }

    fn datos() -> Datos {
        let destino = buscar("macos-arm64").expect("destino");
        Datos {
            destino,
            version: "0.1.0".to_owned(),
            epoch: 1_765_000_000,
            rustc: "rustc 1.100.1".to_owned(),
            firma: "sin_firmar".to_owned(),
            notarizacion: "no".to_owned(),
            herramientas: vec!["list_courses".to_owned(), "get_my_grades".to_owned()],
            mcp: componente(
                destino,
                NOMBRE_MCP,
                crate::manifiesto::ROL_MCP,
                &"ab".repeat(32),
            ),
            ui: componente(
                destino,
                NOMBRE_UI,
                crate::manifiesto::ROL_UI,
                &"cd".repeat(32),
            ),
        }
    }

    fn para_windows() -> Datos {
        let mut datos = datos();
        datos.destino = buscar("windows-x64").expect("destino");
        let destino = datos.destino;
        datos.mcp.archivo = destino.ruta_componente(NOMBRE_MCP);
        datos.ui.archivo = destino.ruta_componente(NOMBRE_UI);
        datos
    }

    // La revisión del piloto encontró esto: el LEEME de un `.zip` mandaba `tar -xf` y
    // `./instalar.sh`, y el de un `.tar` mandaba `Expand-Archive`. Cada artefacto explica solo su
    // sistema, y esto lo sujeta.
    #[test]
    fn el_leeme_solo_explica_el_sistema_de_su_artefacto() {
        let unix = leeme(&datos());
        assert!(
            unix.contains("tar -xf campus-usc-mcp-0.1.0-macos-arm64.tar"),
            "{unix}"
        );
        assert!(unix.contains("./instalar.sh --desinstalar"));
        for ajeno in ["Expand-Archive", "instalar.ps1", "PowerShell"] {
            assert!(
                !unix.contains(ajeno),
                "el LEEME de un .tar no puede hablar de {ajeno}"
            );
        }
        assert!(
            unix.contains("XDG_DATA_HOME"),
            "la ruta tiene que ser la de verdad"
        );

        let windows = leeme(&para_windows());
        assert!(
            windows.contains("Expand-Archive campus-usc-mcp-0.1.0-windows-x64.zip"),
            "{windows}"
        );
        assert!(windows.contains("instalar.ps1 -Desinstalar"));
        assert!(windows.contains("%LOCALAPPDATA%"));
        for ajeno in ["tar -xf", "./instalar.sh", "shasum"] {
            assert!(
                !windows.contains(ajeno),
                "el LEEME de un .zip no puede hablar de {ajeno}"
            );
        }
    }

    // Sin lista anunciada, el LEEME no puede inventarse un recuento: dice cero y «ninguna».
    #[test]
    fn sin_herramientas_el_leeme_no_inventa_un_recuento() {
        let mut datos = datos();
        datos.herramientas.clear();
        let texto = leeme(&datos);
        assert!(texto.contains("0 herramientas"), "{texto}");
        assert!(texto.contains(": ninguna."), "{texto}");
        assert!(!texto.contains("cuatro"), "{texto}");
    }

    // Las tres subórdenes de la CLI del MCP y el arranque de la ventana se nombran en el LEEME: es
    // lo único que un lector tiene para saber qué hace cada fichero.
    #[test]
    fn el_leeme_nombra_los_dos_componentes_y_lo_que_hace_cada_uno() {
        let texto = leeme(&datos());
        assert!(texto.contains("bin/campus-usc-mcp"), "{texto}");
        assert!(texto.contains("bin/campus-usc-ui"), "{texto}");
        for orden in ["manifest", "call", "doctor"] {
            assert!(texto.contains(orden), "el LEEME no nombra «{orden}»");
        }
        assert!(texto.contains("stdio"));
        assert!(texto.contains("--resumen"));
        assert!(
            texto.contains("marketplace"),
            "el límite de ChatGPT se dice"
        );
        let windows = leeme(&para_windows());
        // Dentro del artefacto las rutas son POSIX en los seis destinos —`bin/` con `/` es la ruta de
        // `SHA256SUMS`, del manifiesto y de la entrada del ZIP—, también en Windows: el LEEME lo dice
        // como es y no como lo escribiría el Explorador.
        assert!(windows.contains("bin/campus-usc-mcp.exe"), "{windows}");
        assert!(windows.contains("bin/campus-usc-ui.exe"), "{windows}");
    }

    // El LEEME de cliente es el único sitio donde un lector puede enterarse de qué documentos hay,
    // de qué no trae catálogo y de que nada se ha probado en un cliente real.
    #[test]
    fn el_leeme_de_cliente_nombra_los_documentos_y_el_paquete() {
        let texto = leeme_cliente(&datos());
        for esperado in [
            "cliente/mcp.json",
            "cliente/plugin.json",
            "cliente/manifest.json",
            "cliente/LEEME-cliente.md",
            "campus-usc-mcp-0.1.0-macos-arm64.mcpb",
            "campus-usc-mcp-0.1.0-macos-arm64.mcpb.sha256",
            "marketplace.json",
            "desde su interfaz",
            "No declara nada en la configuración de nadie",
            "No está firmado ni notarizado",
            "No trae icono",
            "nada probado en un cliente real",
        ] {
            assert!(
                texto.contains(esperado),
                "el LEEME de cliente no dice «{esperado}»: {texto}"
            );
        }
        // La ventana primero y los instaladores como automatización, no al revés.
        let ventana = texto.find("la ventana").expect("la ventana");
        let automatizacion = texto.find("automatización").expect("la automatización");
        assert!(
            ventana < automatizacion,
            "la ventana va antes que los instaladores"
        );
        assert!(
            texto.contains("bin/campus-usc-ui"),
            "la ventana se nombra con su ruta: {texto}"
        );
    }

    #[test]
    fn el_leeme_del_artefacto_nombra_la_carpeta_de_cliente_y_el_paquete() {
        let texto = leeme(&datos());
        for esperado in [
            "cliente/mcp.json",
            "cliente/manifest.json",
            "campus-usc-mcp-0.1.0-macos-arm64.mcpb",
            "campus-usc-mcp-0.1.0-macos-arm64.mcpb.sha256",
        ] {
            assert!(texto.contains(esperado), "el LEEME no dice «{esperado}»");
        }
        // Y la ventana es el camino de la persona, dicho antes que el instalador.
        let ventana = texto
            .find("camino de la persona")
            .expect("el camino de la persona");
        let instalar = texto.find("## Instalar").expect("la sección de instalar");
        assert!(
            ventana < instalar,
            "la ventana se presenta antes de las órdenes de instalación"
        );
    }

    #[test]
    fn el_leeme_lleva_los_dos_hashes_y_sus_tamaños() {
        let texto = leeme(&datos());
        assert!(texto.contains(&"ab".repeat(32)));
        assert!(texto.contains(&"cd".repeat(32)));
        assert!(texto.contains("2025-12-06"));
        assert!(texto.contains("0.1.0"));
        assert!(texto.contains("Mach-O arm64"));
    }

    // PowerShell lee `$loquesea:` como una variable con unidad (`$env:PATH`) y el script entero deja
    // de analizarse: pasó en el primer CI de Windows con `$sumas:`. Aquí se vigila sin Windows.
    #[test]
    fn el_instalador_de_windows_no_tiene_variables_con_dos_puntos() {
        let texto = instalador(&para_windows());
        let mut sospechosas = Vec::new();
        let bytes = texto.as_bytes();
        for (indice, byte) in bytes.iter().enumerate() {
            if *byte != b':' || indice == 0 {
                continue;
            }
            let mut inicio = indice;
            while inicio > 0
                && (bytes[inicio - 1].is_ascii_alphanumeric() || bytes[inicio - 1] == b'_')
            {
                inicio -= 1;
            }
            if inicio == 0 || bytes[inicio - 1] != b'$' || inicio < 2 {
                continue;
            }
            let nombre = &texto[inicio..indice];
            if nombre != "env" {
                sospechosas.push(format!(
                    "${}:{}",
                    nombre,
                    &texto[indice..(indice + 12).min(texto.len())]
                ));
            }
        }
        assert!(
            sospechosas.is_empty(),
            "variables con dos puntos: {sospechosas:?}"
        );
    }

    #[test]
    fn el_instalador_sale_segun_el_formato_del_destino() {
        let windows = instalador(&para_windows());
        assert!(windows.contains("campus-usc-mcp.exe"));
        assert!(windows.contains("campus-usc-ui.exe"));
        let unix = instalador(&datos());
        assert!(unix.contains("#!/bin/sh"));
        assert!(unix.contains("bin/campus-usc-mcp"));
        assert!(unix.contains("bin/campus-usc-ui"));
    }

    #[test]
    fn no_queda_ningun_hueco_sin_rellenar() {
        for (nombre, texto) in [
            ("LEEME.md", leeme(&datos())),
            ("LEEME-cliente.md", leeme_cliente(&datos())),
            ("LEEME-cliente.md (Windows)", leeme_cliente(&para_windows())),
            ("instalar.sh", instalador(&datos())),
            ("instalar.ps1", instalador(&para_windows())),
        ] {
            assert!(
                !texto.contains("{{"),
                "{nombre} se quedó con un hueco: {}",
                texto
                    .match_indices("{{")
                    .map(|(i, _)| &texto[i..(i + 30).min(texto.len())])
                    .collect::<Vec<_>>()
                    .join(" | ")
            );
        }
    }

    #[test]
    fn el_instalador_de_windows_es_powershell_y_el_de_unix_sh() {
        let windows = instalador(&para_windows());
        assert!(
            windows.contains("param("),
            "tiene que ser un script de PowerShell"
        );
        assert!(!windows.starts_with("#!/bin/sh"));
        let unix = instalador(&datos());
        assert!(unix.starts_with("#!/bin/sh"), "tiene que ser POSIX sh");
    }

    #[test]
    fn sustituir_no_toca_lo_que_no_es_un_hueco() {
        let texto = sustituir("hola {{A}} y {B} y {{OTRA}}", &[("A", "mundo")]);
        assert_eq!(texto, "hola mundo y {B} y {{OTRA}}");
    }
}
