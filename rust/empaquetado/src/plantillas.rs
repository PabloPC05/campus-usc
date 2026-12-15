//! Las plantillas que viajan dentro del artefacto, con sus huecos rellenos al empaquetar.
//!
//! Están en `plantillas/` y se compilan dentro del binario con `include_str!`: un artefacto no
//! depende de que exista el repositorio donde se construyó.

use crate::destinos::{Destino, Formato, PAQUETE};
use crate::manifiesto::Datos;

/// El LEEME que se lee al descomprimir.
pub(crate) const LEEME: &str = include_str!("../plantillas/LEEME.md");
/// El instalador de macOS y Linux.
pub(crate) const INSTALAR_SH: &str = include_str!("../plantillas/instalar.sh");
/// El instalador de Windows.
pub(crate) const INSTALAR_PS1: &str = include_str!("../plantillas/instalar.ps1");

/// Sustituye `{{CLAVE}}` por su valor.
///
/// No usa expresiones regulares ni un motor de plantillas: son unos cuantos huecos y una sustitución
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
        ("PAQUETE", PAQUETE.to_owned()),
        ("VERSION", datos.version.clone()),
        ("DESTINO", datos.destino.id.to_owned()),
        ("SISTEMA", datos.destino.sistema.to_owned()),
        ("ARCHIVO", datos.destino.archivo(&datos.version)),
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
        ("CUANTAS_BINARIOS", datos.binarios.len().to_string()),
        ("NOTA_CLIENTE", nota_de_cliente(datos.destino)),
        // Las tres formas de decir «qué binarios lleva»: una tabla para el LEEME y una lista que el
        // instalador de cada sistema pueda recorrer sin llamar a nadie más.
        ("BINARIOS", tabla_de_binarios(datos)),
        ("BINARIOS_SH", lista_para_sh(datos)),
        ("BINARIOS_PS", lista_para_ps(datos)),
        ("FUERA_DEL_PAQUETE", bloque_fuera_del_paquete()),
        // Los bloques de órdenes se construyen ya rellenos: si se dejaran con huecos dentro, el
        // orden de sustitución decidiría si salen bien, y eso es una trampa para el siguiente.
        ("INSTALAR", bloque_instalar(datos)),
        ("DESINSTALAR", bloque_desinstalar(datos)),
        ("RUTA", ruta_de_instalacion(datos.destino)),
        ("COMPROBAR", bloque_comprobar(datos)),
    ]
}

/// La tabla de binarios del LEEME: nombre, qué es, tamaño y hash.
fn tabla_de_binarios(datos: &Datos) -> String {
    datos
        .binarios
        .iter()
        .map(|binario| {
            format!(
                "| `{}` | {} | {} | `{}` |",
                binario.nombre, binario.descripcion, binario.bytes, binario.sha256
            )
        })
        .collect::<Vec<String>>()
        .join("\n")
}

/// Los binarios como líneas «nombre sha256», que es lo que recorre `instalar.sh`.
fn lista_para_sh(datos: &Datos) -> String {
    datos
        .binarios
        .iter()
        .map(|binario| format!("{} {}", binario.nombre, binario.sha256))
        .collect::<Vec<String>>()
        .join("\n")
}

/// Los binarios como tabla de PowerShell, que es lo que recorre `instalar.ps1`.
fn lista_para_ps(datos: &Datos) -> String {
    let entradas: Vec<String> = datos
        .binarios
        .iter()
        .map(|binario| {
            format!(
                "    @{{ Nombre = '{}'; Sha256 = '{}' }}",
                binario.nombre, binario.sha256
            )
        })
        .collect();
    format!("@(\n{}\n)", entradas.join("\n"))
}

/// Lo que el paquete no lleva, con su motivo, para el LEEME.
fn bloque_fuera_del_paquete() -> String {
    crate::destinos::FUERA_DEL_PAQUETE
        .iter()
        .map(|excluido| format!("- `{}`: {}.", excluido.nombre, excluido.motivo))
        .collect::<Vec<String>>()
        .join("\n")
}

/// Las órdenes de instalación del sistema al que va el artefacto, y solo las de ese sistema.
fn bloque_instalar(datos: &Datos) -> String {
    let archivo = datos.destino.archivo(&datos.version);
    let carpeta = datos.destino.base(&datos.version);
    let cuantos = datos.binarios.len();
    match datos.destino.formato {
        Formato::Zip => format!(
            "```powershell\nExpand-Archive {archivo} .\ncd {carpeta}\n             powershell -ExecutionPolicy Bypass -File .\\instalar.ps1\n```\n\n             También se puede hacer a mano: los {cuantos} ejecutables de la carpeta **son** el \
             paquete; basta con copiarlos donde quieras. `campus-mcp-rs.exe` es el servidor MCP y \
             `campus-fuentes.exe`, la CLI."
        ),
        Formato::Tar => format!(
            "```sh\ntar -xf {archivo}\ncd {carpeta}\n./instalar.sh\n```\n\n             También se puede hacer a mano: los {cuantos} ejecutables de la carpeta **son** el \
             paquete; basta con copiarlos a donde quieras y darles permiso de ejecución \
             (`chmod 755`). `campus-mcp-rs` es el servidor MCP y `campus-fuentes`, la CLI."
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

/// Dónde deja el instalador los binarios, con el nombre exacto de la variable de cada sistema.
fn ruta_de_instalacion(destino: Destino) -> String {
    match destino.formato {
        Formato::Zip => "%LOCALAPPDATA%\\campus-usc\\<versión>\\<destino>\\  (`-Raiz` lo cambia)"
            .to_owned(),
        Formato::Tar => "${XDG_DATA_HOME:-$HOME/.local/share}/campus-usc/<versión>/<destino>/                           (`--raiz` lo cambia)"
            .to_owned(),
    }
}

/// Cómo comprobar el hash y los binarios, con las herramientas del sistema y lo que cada uno sabe
/// contestar: el servidor habla MCP, la CLI contesta con su inventario.
///
/// En Windows se pide el hash de cada ejecutable por su nombre, con su sha256 al lado como
/// comentario: una línea de `Get-FileHash` por binario se puede copiar y comparar a ojo, mientras que
/// recorrer el `SHA256SUMS` pidiendo ayuda al analizador de PowerShell es donde se rompen los LEEME.
fn bloque_comprobar(datos: &Datos) -> String {
    let mut lineas = Vec::new();
    match datos.destino.formato {
        Formato::Zip => {
            lineas.push("```powershell".to_owned());
            for binario in &datos.binarios {
                lineas.push(format!(
                    "Get-FileHash -Algorithm SHA256 .\\{}    # sha256 {}",
                    binario.nombre, binario.sha256
                ));
            }
            for binario in &datos.binarios {
                match binario.papel {
                    "servidor-mcp" => lineas.push(format!(
                        ".\\{} --version
.\\{} manifest
.\\{} doctor",
                        binario.nombre, binario.nombre, binario.nombre
                    )),
                    _ => lineas.push(format!(
                        ".\\{} --version
.\\{} fuentes",
                        binario.nombre, binario.nombre
                    )),
                }
            }
            lineas.push("```".to_owned());
        }
        Formato::Tar => {
            lineas.push("```sh".to_owned());
            lineas.push(
                "shasum -a 256 -c SHA256SUMS     # sha256sum -c SHA256SUMS en Linux".to_owned(),
            );
            for binario in &datos.binarios {
                match binario.papel {
                    "servidor-mcp" => lineas.push(format!(
                        "./{} --version && ./{} manifest && ./{} doctor",
                        binario.nombre, binario.nombre, binario.nombre
                    )),
                    _ => lineas.push(format!(
                        "./{} --version && ./{} fuentes",
                        binario.nombre, binario.nombre
                    )),
                }
            }
            lineas.push("```".to_owned());
        }
    }
    lineas.join("\n")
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
        Formato::Zip => rellenar(INSTALAR_PS1, datos),
        Formato::Tar => rellenar(INSTALAR_SH, datos),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::destinos::{BINARIOS, Papel, buscar};
    use crate::manifiesto::DatosBinario;

    fn datos() -> Datos {
        Datos {
            destino: buscar("macos-arm64").expect("destino"),
            version: "0.1.0".to_owned(),
            binarios: vec![
                DatosBinario {
                    nombre: "campus-mcp-rs".to_owned(),
                    papel: Papel::Servidor.id(),
                    descripcion: BINARIOS[0].descripcion,
                    sha256: "ab".repeat(32),
                    bytes: 2_447_904,
                    arquitectura: "Mach-O arm64".to_owned(),
                },
                DatosBinario {
                    nombre: "campus-fuentes".to_owned(),
                    papel: Papel::Fuentes.id(),
                    descripcion: BINARIOS[1].descripcion,
                    sha256: "cd".repeat(32),
                    bytes: 983_280,
                    arquitectura: "Mach-O arm64".to_owned(),
                },
            ],
            epoch: 1_765_000_000,
            rustc: "rustc 1.100.1".to_owned(),
            firma: "sin_firmar".to_owned(),
            notarizacion: "no".to_owned(),
            herramientas: vec!["list_courses".to_owned(), "get_my_grades".to_owned()],
        }
    }

    /// En el `.zip` de Windows los ejecutables llevan `.exe`: el nombre de la tabla es el del
    /// fichero que se copia, no el del crate.
    fn para_windows() -> Datos {
        let mut datos = datos();
        datos.destino = buscar("windows-x64").expect("windows-x64");
        for binario in &mut datos.binarios {
            binario.nombre.push_str(".exe");
        }
        datos
    }

    /// Ningún hueco se queda sin rellenar y ninguno se rellena sin estar en la plantilla: las dos
    /// direcciones, porque un `{{X}}` que no existe se queda a la vista en el LEEME del que descarga.
    #[test]
    fn las_plantillas_y_los_valores_casan_en_las_dos_direcciones() {
        let valores = pares(&datos());
        let claves: Vec<&str> = valores.iter().map(|(clave, _)| *clave).collect();
        for (nombre, plantilla) in [
            ("LEEME.md", LEEME),
            ("instalar.sh", INSTALAR_SH),
            ("instalar.ps1", INSTALAR_PS1),
        ] {
            // Todos los huecos de la plantilla tienen valor.
            let mut resto = plantilla;
            while let Some(inicio) = resto.find("{{") {
                let resto_corto = &resto[inicio + 2..];
                let fin = resto_corto
                    .find("}}")
                    .unwrap_or_else(|| panic!("{nombre}: «{{{{» sin cerrar"));
                let clave = &resto_corto[..fin];
                assert!(
                    claves.contains(&clave),
                    "{nombre} usa {{{{{clave}}}}} y no hay valor para esa clave"
                );
                resto = &resto_corto[fin + 2..];
            }
            // Y no queda ninguno sin sustituir al rellenar.
            let texto = rellenar(plantilla, &datos());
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
    fn el_leeme_dice_el_destino_la_fecha_y_los_dos_hashes() {
        let texto = leeme(&datos());
        assert!(texto.contains("macos-arm64"));
        assert!(texto.contains(&"ab".repeat(32)));
        assert!(texto.contains(&"cd".repeat(32)));
        assert!(texto.contains("2025-12-06"));
        assert!(texto.contains("0.1.0"));
        assert!(texto.contains("`campus-mcp-rs`"));
        assert!(texto.contains("`campus-fuentes`"));
    }

    /// Lo que el paquete no lleva tiene que estar dicho en el LEEME, no solo en el manifiesto.
    #[test]
    fn el_leeme_dice_que_la_ventana_no_viaja() {
        let texto = leeme(&datos());
        assert!(texto.contains("Lo que este paquete no lleva"));
        assert!(texto.contains("campus-usc-ui"), "{texto}");
        assert!(texto.contains("ventana"), "{texto}");
    }

    #[test]
    fn el_instalador_de_windows_es_powershell_y_el_de_unix_sh() {
        let windows = instalador(&para_windows());
        assert!(
            windows.contains("param("),
            "tiene que ser un script de PowerShell"
        );
        assert!(windows.contains("'campus-mcp-rs.exe'"), "{windows}");
        assert!(windows.contains("'campus-fuentes.exe'"), "{windows}");
        assert!(!windows.starts_with("#!/bin/sh"));
        let unix = instalador(&datos());
        assert!(unix.starts_with("#!/bin/sh"), "tiene que ser POSIX sh");
        assert!(unix.contains("campus-mcp-rs"), "{unix}");
        assert!(unix.contains("campus-fuentes"), "{unix}");
    }

    /// El `$sumas:` del primer CI de Windows: una variable con dos puntos rompe el script.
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
        assert!(instalador(&para_windows()).contains("instalar.ps1"));
        assert!(instalador(&datos()).contains("#!/bin/sh"));
    }

    /// Cada binario del paquete aparece en los dos instaladores con su hash, y la lista del `.sh`
    /// es la que el script espera: «nombre sha256» por línea.
    #[test]
    fn los_dos_instaladores_llevan_todos_los_binarios() {
        let datos = datos();
        let sh = instalador(&datos);
        for binario in &datos.binarios {
            assert!(
                sh.contains(&format!("{} {}", binario.nombre, binario.sha256)),
                "el instalador de unix no lleva {}",
                binario.nombre
            );
        }
        let windows = para_windows();
        let ps = instalador(&windows);
        for binario in &windows.binarios {
            assert!(
                ps.contains(&format!(
                    "Nombre = '{}'; Sha256 = '{}'",
                    binario.nombre, binario.sha256
                )),
                "el instalador de Windows no lleva {}",
                binario.nombre
            );
        }
    }

    /// En Windows, una orden de `Get-FileHash` por binario y con el sha256 al lado: se copia, se
    /// compara a ojo y no depende de que el analizador entienda nada raro.
    #[test]
    fn el_leeme_de_windows_pide_el_hash_de_cada_binario() {
        let texto = leeme(&para_windows());
        for binario in para_windows().binarios {
            let linea = format!(
                "Get-FileHash -Algorithm SHA256 .\\{}    # sha256 {}",
                binario.nombre, binario.sha256
            );
            assert!(texto.contains(&linea), "falta «{linea}» en:\n{texto}");
        }
        assert!(texto.contains(".\\campus-mcp-rs.exe doctor"), "{texto}");
        assert!(texto.contains(".\\campus-fuentes.exe fuentes"), "{texto}");
    }

    #[test]
    fn sustituir_no_toca_lo_que_no_es_un_hueco() {
        let texto = sustituir("hola {{A}} y {B} y {{OTRA}}", &[("A", "mundo")]);
        assert_eq!(texto, "hola mundo y {B} y {{OTRA}}");
    }
}
