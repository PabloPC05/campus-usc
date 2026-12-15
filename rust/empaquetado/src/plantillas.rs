//! Las plantillas que viajan dentro del artefacto, con sus huecos rellenos al empaquetar.
//!
//! Están en `plantillas/` y se compilan dentro del binario con `include_str!`: un artefacto no
//! depende de que exista el repositorio donde se construyó.

use crate::destinos::{Destino, Formato};
use crate::manifiesto::Datos;

/// El LEEME que se lee al descomprimir.
pub(crate) const LEEME: &str = include_str!("../plantillas/LEEME.md");
/// El instalador de macOS y Linux.
pub(crate) const INSTALAR_SH: &str = include_str!("../plantillas/instalar.sh");
/// El instalador de Windows.
pub(crate) const INSTALAR_PS1: &str = include_str!("../plantillas/instalar.ps1");

/// Sustituye `{{CLAVE}}` por su valor.
///
/// No usa expresiones regulares ni un motor de plantillas: son cinco claves y una sustitución de
/// texto. Si una clave se queda sin sustituir, la prueba de las plantillas lo dice.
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
        ("NOMBRE", crate::destinos::NOMBRE_BINARIO.to_owned()),
        ("VERSION", datos.version.clone()),
        ("DESTINO", datos.destino.id.to_owned()),
        ("SISTEMA", datos.destino.sistema.to_owned()),
        ("TRIPLE", datos.destino.triple.to_owned()),
        ("PLATAFORMA", datos.destino.plataforma.to_owned()),
        ("MAQUINA", datos.destino.maquina.to_owned()),
        ("BINARIO", datos.destino.ejecutable()),
        ("ARCHIVO", datos.destino.archivo(&datos.version)),
        ("CARPETA", datos.destino.base(&datos.version)),
        ("SHA256", datos.sha256.clone()),
        ("FECHA", crate::fechas::iso_dia(datos.epoch)),
        ("PROTOCOLO", crate::manifiesto::PROTOCOLO.to_owned()),
        ("FIRMA", datos.firma.clone()),
        ("NOTARIZACION", datos.notarizacion.clone()),
        (
            "HERRAMIENTAS",
            datos
                .herramientas
                .iter()
                .map(|nombre| format!("`{nombre}`"))
                .collect::<Vec<String>>()
                .join(", "),
        ),
        ("CUANTAS", datos.herramientas.len().to_string()),
        ("NOTA_CLIENTE", nota_de_cliente(datos.destino)),
        ("ARQUITECTURA", datos.arquitectura.clone()),
        // Los bloques de órdenes se construyen ya rellenos: si se dejaran con huecos dentro, el
        // orden de sustitución decidiría si salen bien, y eso es una trampa para el siguiente.
        ("INSTALAR", bloque_instalar(datos)),
        ("DESINSTALAR", bloque_desinstalar(datos)),
        ("RUTA", ruta_de_instalacion(datos.destino)),
        ("COMPROBAR", bloque_comprobar(datos)),
    ]
}

/// Las órdenes de instalación del sistema al que va el artefacto, y solo las de ese sistema.
fn bloque_instalar(datos: &Datos) -> String {
    let archivo = datos.destino.archivo(&datos.version);
    let carpeta = datos.destino.base(&datos.version);
    match datos.destino.formato {
        Formato::Zip => format!(
            "```powershell\nExpand-Archive {archivo} .\ncd {carpeta}\n             powershell -ExecutionPolicy Bypass -File .\\instalar.ps1\n```\n\n             También se puede hacer a mano: `campus-usc-mcp.exe` **es** el servidor; basta con \
             copiarlo a donde quieras."
        ),
        Formato::Tar => format!(
            "```sh\ntar -xf {archivo}\ncd {carpeta}\n./instalar.sh\n```\n\n             También se puede hacer a mano: el binario de la carpeta **es** el servidor; basta con \
             copiarlo a donde quieras y darle permiso de ejecución (`chmod 755`)."
        ),
    }
}

/// Las órdenes de desinstalación del sistema al que va el artefacto.
fn bloque_desinstalar(datos: &Datos) -> String {
    let carpeta = datos.destino.base(&datos.version);
    match datos.destino.formato {
        Formato::Zip => format!(
            "```powershell\ncd {carpeta}\n             powershell -ExecutionPolicy Bypass -File .\\instalar.ps1 -Desinstalar\n```"
        ),
        Formato::Tar => format!("```sh\ncd {carpeta}\n./instalar.sh --desinstalar\n```"),
    }
}

/// Dónde deja el instalador el binario, con el nombre exacto de la variable de cada sistema.
fn ruta_de_instalacion(destino: Destino) -> String {
    match destino.formato {
        Formato::Zip => "%LOCALAPPDATA%\\campus-usc-mcp\\<versión>\\<destino>\\  (`-Raiz` lo cambia)"
            .to_owned(),
        Formato::Tar => "${XDG_DATA_HOME:-$HOME/.local/share}/campus-usc-mcp/<versión>/<destino>/                           (`--raiz` lo cambia)"
            .to_owned(),
    }
}

/// Cómo comprobar el hash y el binario, con las herramientas del sistema.
fn bloque_comprobar(datos: &Datos) -> String {
    let ejecutable = datos.destino.ejecutable();
    match datos.destino.formato {
        Formato::Zip => format!(
            "```powershell\nGet-FileHash -Algorithm SHA256 .\\{ejecutable}\n             .\\{ejecutable} --version\n.\\{ejecutable} manifest\n             .\\{ejecutable} doctor\n```"
        ),
        Formato::Tar => format!(
            "```sh\nshasum -a 256 -c SHA256SUMS     # sha256sum -c SHA256SUMS en Linux\n             ./{ejecutable} --version\n./{ejecutable} manifest\n./{ejecutable} doctor\n```"
        ),
    }
}

/// La nota honesta sobre el cliente para este destino: documentado o no, y con su motivo.
fn nota_de_cliente(destino: Destino) -> String {
    if destino.cliente_documentado {
        format!(
            "Sobre el cliente: {}. Aun así, este artefacto no se ha probado contra un cliente real.",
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

/// El instalador del destino: `.sh` o `.ps1`, según el formato de su artefacto.
///
/// El formato sale del propio destino de los datos: no hay forma de pedir un `.ps1` para un
/// artefacto que viaja en `.tar` y quedarse con un instalador que no arranca.
#[must_use]
pub(crate) fn instalador(datos: &Datos) -> String {
    match datos.destino.formato {
        crate::destinos::Formato::Zip => rellenar(INSTALAR_PS1, datos),
        crate::destinos::Formato::Tar => rellenar(INSTALAR_SH, datos),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::destinos::buscar;

    fn datos() -> Datos {
        Datos {
            destino: buscar("macos-arm64").expect("destino"),
            version: "0.1.0".to_owned(),
            sha256: "ab".repeat(32),
            bytes: 10,
            epoch: 1_765_000_000,
            rustc: "rustc 1.100.1".to_owned(),
            firma: "sin_firmar".to_owned(),
            notarizacion: "no".to_owned(),
            herramientas: vec!["list_courses".to_owned(), "get_my_grades".to_owned()],
            arquitectura: "Mach-O arm64".to_owned(),
        }
    }

    fn para_windows() -> Datos {
        let mut datos = datos();
        datos.destino = buscar("windows-x64").expect("destino");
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
        assert!(unix.contains("sha256 del binario: "));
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
        assert!(instalador(&para_windows()).contains("campus-usc-mcp.exe"));
        assert!(instalador(&datos()).contains("#!/bin/sh"));
    }

    #[test]
    fn no_queda_ningun_hueco_sin_rellenar() {
        for (nombre, texto) in [
            ("LEEME.md", leeme(&datos())),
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
    fn el_leeme_dice_el_destino_la_fecha_y_el_sha() {
        let texto = leeme(&datos());
        assert!(texto.contains("macos-arm64"));
        assert!(texto.contains(&"ab".repeat(32)));
        assert!(texto.contains("2025-12-06"));
        assert!(texto.contains("0.1.0"));
    }

    #[test]
    fn el_instalador_de_windows_es_powershell_y_el_de_unix_sh() {
        let windows = instalador(&para_windows());
        assert!(
            windows.contains("param("),
            "tiene que ser un script de PowerShell"
        );
        assert!(windows.contains("campus-usc-mcp.exe"));
        assert!(!windows.starts_with("#!/bin/sh"));
        let unix = instalador(&datos());
        assert!(unix.starts_with("#!/bin/sh"), "tiene que ser POSIX sh");
        assert!(unix.contains("campus-usc-mcp"));
    }

    #[test]
    fn sustituir_no_toca_lo_que_no_es_un_hueco() {
        let texto = sustituir("hola {{A}} y {B} y {{OTRA}}", &[("A", "mundo")]);
        assert_eq!(texto, "hola mundo y {B} y {{OTRA}}");
    }
}
