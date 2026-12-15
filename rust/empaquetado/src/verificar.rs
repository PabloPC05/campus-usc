//! Verificar un artefacto desplegado: manifiesto, hash, permisos y contrato stdio.
//!
//! Se verifica **la carpeta que ha salido del archivo**, no el archivo en sí: `tar -xf` y
//! `Expand-Archive` son las herramientas que va a usar quien descargue esto, así que el camino que
//! se prueba es el mismo. Que el archivo se pueda descomprimir lo demuestra CI al descomprimirlo.
//!
//! Las comprobaciones no miran el código: hablan con el binario. Eso incluye el saludo MCP con la
//! revisión negociada, el listado, una llamada comparada con el dorado del oráculo y la salida
//! ordenada al cerrar la entrada — el mismo contrato de `crates/campus-cli/tests/stdio.rs`, que es
//! lo que #44 (el arnés) puede dar por hecho sin volver a montarlo.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::destinos::{self, Destino};
use crate::manifiesto;
use crate::stdio::Sesion;

/// Las cuatro herramientas que el piloto anuncia, en su orden.
///
/// Es la regla 1 del contrato de paridad (`docs/PARITY-CONTRACT.md`): lo que un cliente ve son estas
/// cuatro y nada más. Se compara con esta lista y no con la del manifiesto para no dar por buena una
/// lista que el propio artefacto se escribió.
pub(crate) const HERRAMIENTAS_DEL_PILOTO: [&str; 4] = [
    "get_my_grades",
    "list_courses",
    "list_pending_work",
    "simulate_grade",
];

/// Qué verificar y con cuánta paciencia.
#[derive(Debug)]
pub(crate) struct Opciones {
    /// La carpeta desplegada (`campus-usc-mcp-<versión>-<destino>`).
    pub directorio: PathBuf,
    /// El dorado del oráculo con el caso de referencia.
    pub fixtures: PathBuf,
    /// Cuánto se espera a cada respuesta del servidor.
    pub limite: Duration,
}

/// Una comprobación y su resultado.
#[derive(Debug)]
pub(crate) struct Comprobacion {
    /// Qué se comprobó.
    pub nombre: String,
    /// Si pasó.
    pub ok: bool,
    /// El detalle: el número, el texto o el motivo del fallo.
    pub detalle: String,
}

/// El resultado de verificar un artefacto.
#[derive(Debug)]
pub(crate) struct Informe {
    /// La carpeta verificada.
    pub directorio: PathBuf,
    /// El destino declarado.
    pub destino: String,
    /// La versión declarada.
    pub version: String,
    /// Las comprobaciones, en orden.
    pub comprobaciones: Vec<Comprobacion>,
}

impl Informe {
    /// Si no ha fallado ninguna comprobación.
    #[must_use]
    pub(crate) fn ok(&self) -> bool {
        self.comprobaciones
            .iter()
            .all(|comprobacion| comprobacion.ok)
    }

    /// Cuántas han fallado.
    #[must_use]
    pub(crate) fn fallos(&self) -> usize {
        self.comprobaciones
            .iter()
            .filter(|comprobacion| !comprobacion.ok)
            .count()
    }

    /// El informe para leer en una terminal.
    #[must_use]
    pub(crate) fn texto(&self) -> String {
        let mut lineas = vec![format!(
            "· {} (destino {}, versión {})",
            self.directorio.display(),
            self.destino,
            self.version
        )];
        for comprobacion in &self.comprobaciones {
            let marca = if comprobacion.ok { "ok  " } else { "FALLO" };
            lineas.push(format!(
                "  {marca} {}: {}",
                comprobacion.nombre, comprobacion.detalle
            ));
        }
        lineas.push(format!(
            "{} comprobaciones, {} fallos",
            self.comprobaciones.len(),
            self.fallos()
        ));
        lineas.join("\n")
    }

    /// El informe para encadenar en un script.
    #[must_use]
    pub(crate) fn json(&self) -> Value {
        json!({
            "directorio": self.directorio.display().to_string(),
            "destino": self.destino,
            "version": self.version,
            "ok": self.ok(),
            "fallos": self.fallos(),
            "comprobaciones": self.comprobaciones.iter().map(|comprobacion| json!({
                "nombre": comprobacion.nombre,
                "ok": comprobacion.ok,
                "detalle": comprobacion.detalle,
            })).collect::<Vec<Value>>(),
        })
    }
}

/// Un acumulador de comprobaciones.
#[derive(Debug, Default)]
struct Recolector {
    comprobaciones: Vec<Comprobacion>,
}

impl Recolector {
    fn anotar(&mut self, nombre: &str, resultado: Result<String, String>) {
        match resultado {
            Ok(detalle) => self.comprobaciones.push(Comprobacion {
                nombre: nombre.to_owned(),
                ok: true,
                detalle,
            }),
            Err(detalle) => self.comprobaciones.push(Comprobacion {
                nombre: nombre.to_owned(),
                ok: false,
                detalle,
            }),
        }
    }
}

/// Verifica la carpeta desplegada.
///
/// # Errors
///
/// Solo si falta el manifiesto o no se puede leer: sin él no hay nada que verificar y seguir
/// comprobando daría un informe con pinta de bueno. Todo lo demás se anota como fallo.
pub(crate) fn ejecutar(opciones: &Opciones) -> Result<Informe, String> {
    let ruta_manifiesto = opciones.directorio.join("artefacto.json");
    if !ruta_manifiesto.is_file() {
        return Err(format!(
            "{} no tiene artefacto.json: no parece un artefacto desplegado",
            opciones.directorio.display()
        ));
    }
    let documento = manifiesto::leer(&ruta_manifiesto)?;
    let destino_id = texto(&documento, "destino")?;
    let version = texto(&documento, "version")?;
    let destino = destinos::buscar(&destino_id).ok_or_else(|| {
        format!(
            "«{destino_id}» no es un destino conocido: {}",
            ruta_manifiesto.display()
        )
    })?;

    let mut recolector = Recolector::default();
    let binario = opciones.directorio.join(&texto(&documento, "contenido")?);

    recolector.anotar("manifiesto", comprobar_manifiesto(&documento, destino));
    recolector.anotar(
        "ficheros del artefacto",
        comprobar_ficheros(&opciones.directorio, destino),
    );
    recolector.anotar("sha256 del binario", comprobar_hash(&binario, &documento));
    recolector.anotar("tamaño del binario", comprobar_tamano(&binario, &documento));
    recolector.anotar(
        "SHA256SUMS",
        comprobar_sumas(&opciones.directorio, &binario, &documento),
    );
    recolector.anotar(
        "arquitectura del fichero",
        comprobar_arquitectura(&binario, destino),
    );
    recolector.anotar("permiso de ejecución", comprobar_permiso(&binario));
    recolector.anotar("--version", comprobar_version(&binario, &version));
    recolector.anotar("manifest", comprobar_herramientas(&binario));
    recolector.anotar(
        "contrato stdio",
        comprobar_protocolo(&binario, &documento, &opciones.fixtures, opciones.limite),
    );

    Ok(Informe {
        directorio: opciones.directorio.clone(),
        destino: destino_id,
        version,
        comprobaciones: recolector.comprobaciones,
    })
}

fn texto(documento: &Value, clave: &str) -> Result<String, String> {
    documento[clave]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("el manifiesto no trae «{clave}» como texto"))
}

fn comprobar_manifiesto(documento: &Value, destino: Destino) -> Result<String, String> {
    if documento["esquema"] != manifiesto::ESQUEMA {
        return Err(format!(
            "esquema {} y se esperaba {}",
            documento["esquema"],
            manifiesto::ESQUEMA
        ));
    }
    if documento["triple"] != destino.triple {
        return Err(format!(
            "triple «{}» y el destino {} es {}",
            documento["triple"], destino.id, destino.triple
        ));
    }
    if documento["nombre"] != crate::destinos::NOMBRE_BINARIO {
        return Err(format!("nombre «{}»", documento["nombre"]));
    }
    if documento["protocolo"] != manifiesto::PROTOCOLO {
        return Err(format!(
            "protocolo «{}» y este verificador habla {}",
            documento["protocolo"],
            manifiesto::PROTOCOLO
        ));
    }
    let firma = documento["firma"].as_str().unwrap_or("?");
    let notarizacion = documento["notarizacion"].as_str().unwrap_or("?");
    Ok(format!(
        "esquema {}, triple {}, firma {firma}, notarización {notarizacion}",
        manifiesto::ESQUEMA,
        destino.triple
    ))
}

fn comprobar_ficheros(directorio: &Path, destino: Destino) -> Result<String, String> {
    let obligatorios = [
        destino.ejecutable(),
        "LEEME.md".to_owned(),
        "artefacto.json".to_owned(),
        "SHA256SUMS".to_owned(),
        destino.instalador().to_owned(),
    ];
    let mut faltan = Vec::new();
    for nombre in &obligatorios {
        let ruta = directorio.join(nombre);
        match std::fs::metadata(&ruta) {
            Ok(meta) if meta.is_file() && meta.len() > 0 => {}
            _ => faltan.push(nombre.clone()),
        }
    }
    if faltan.is_empty() {
        Ok(format!(
            "{} ficheros, todos con contenido",
            obligatorios.len()
        ))
    } else {
        Err(format!("faltan o están vacíos: {}", faltan.join(", ")))
    }
}

fn comprobar_hash(binario: &Path, documento: &Value) -> Result<String, String> {
    let declarado = texto(documento, "sha256")?;
    let real = manifiesto::hash_de(binario)?;
    if declarado == real {
        Ok(real)
    } else {
        Err(format!(
            "el manifiesto dice {declarado} y el fichero es {real}"
        ))
    }
}

fn comprobar_tamano(binario: &Path, documento: &Value) -> Result<String, String> {
    let declarado = documento["bytes"]
        .as_u64()
        .ok_or_else(|| "el manifiesto no trae «bytes»".to_owned())?;
    let real = std::fs::metadata(binario)
        .map_err(|error| format!("no se pudo leer {}: {error}", binario.display()))?
        .len();
    if declarado == real {
        Ok(format!("{real} bytes"))
    } else {
        Err(format!(
            "el manifiesto dice {declarado} y el fichero tiene {real}"
        ))
    }
}

fn comprobar_sumas(directorio: &Path, binario: &Path, documento: &Value) -> Result<String, String> {
    let ruta = directorio.join("SHA256SUMS");
    let contenido = std::fs::read_to_string(&ruta)
        .map_err(|error| format!("no se pudo leer {}: {error}", ruta.display()))?;
    let declarado = texto(documento, "sha256")?;
    let real = manifiesto::hash_de(binario)?;
    let nombre = texto(documento, "contenido")?;
    let esperado = format!("{declarado}  {nombre}");
    let lineas: Vec<&str> = contenido.lines().map(str::trim_end).collect();
    if lineas.iter().any(|linea| *linea == esperado) && declarado == real {
        Ok(format!("{nombre} declarado y comprobado"))
    } else {
        Err(format!(
            "SHA256SUMS dice «{}» y el fichero es {real}",
            lineas.join(" / ")
        ))
    }
}

/// Que el fichero sea de verdad del destino que el manifiesto declara.
///
/// Es la comprobación que no se puede falsear escribiendo el manifiesto: se lee el ejecutable, no
/// el documento. Sin ella, el `triple` del manifiesto solo se compara consigo mismo.
fn comprobar_arquitectura(binario: &Path, destino: Destino) -> Result<String, String> {
    let bytes = std::fs::read(binario)
        .map_err(|error| format!("no se pudo leer {}: {error}", binario.display()))?;
    let descripcion = crate::binario::describir(&bytes)?;
    crate::binario::comprobar(&descripcion, destino)
}

#[cfg(unix)]
fn comprobar_permiso(binario: &Path) -> Result<String, String> {
    use std::os::unix::fs::PermissionsExt;
    let modo = std::fs::metadata(binario)
        .map_err(|error| format!("no se pudo leer {}: {error}", binario.display()))?
        .permissions()
        .mode();
    if modo & 0o111 != 0 {
        Ok(format!("{:04o}", modo & 0o777))
    } else {
        Err(format!(
            "{:04o}: sin bit de ejecución, el cliente no podría arrancarlo",
            modo & 0o777
        ))
    }
}

#[cfg(not(unix))]
fn comprobar_permiso(_binario: &Path) -> Result<String, String> {
    Ok("no aplica: Windows no tiene bits de permiso".to_owned())
}

fn comprobar_version(binario: &Path, version: &str) -> Result<String, String> {
    let real = crate::empaquetar::version_del_binario(binario)?;
    if real == version {
        Ok(real)
    } else {
        Err(format!(
            "el binario dice «{real}» y el manifiesto «{version}»"
        ))
    }
}

fn comprobar_herramientas(binario: &Path) -> Result<String, String> {
    let herramientas = crate::empaquetar::herramientas_del_binario(binario)?;
    let esperadas: Vec<String> = HERRAMIENTAS_DEL_PILOTO
        .iter()
        .map(|nombre| (*nombre).to_owned())
        .collect();
    if herramientas == esperadas {
        Ok(format!(
            "{} herramientas, en el orden del contrato",
            herramientas.len()
        ))
    } else {
        Err(format!(
            "anuncia [{}] y el contrato dice [{}]",
            herramientas.join(", "),
            esperadas.join(", ")
        ))
    }
}

// La función es el guion del protocolo, en orden: saludar, listar, llamar y cerrar. Partirla en
// trozos escondería que el orden importa y que cada paso depende del anterior.
#[allow(clippy::too_many_lines)]
fn comprobar_protocolo(
    binario: &Path,
    documento: &Value,
    fixtures: &Path,
    limite: Duration,
) -> Result<String, String> {
    let dorado = manifiesto::leer(fixtures)?;
    let caso = dorado["casos"]
        .as_array()
        .and_then(|casos| {
            casos
                .iter()
                .find(|caso| caso["nombre"] == "pendiente_una_parte")
        })
        .ok_or_else(|| {
            format!(
                "{} no trae el caso «pendiente_una_parte»",
                fixtures.display()
            )
        })?
        .clone();
    let mut entorno = Vec::new();
    if let Some(ahora) = dorado["ahora"].as_i64() {
        entorno.push(("CAMPUS_USC_RS_AHORA".to_owned(), ahora.to_string()));
    }
    let protocolo = texto(documento, "protocolo")?;

    let mut sesion = Sesion::arrancar(binario, &entorno)?;
    let saludo = sesion.peticion(
        &json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": protocolo,
                "capabilities": {},
                "clientInfo": {"name": "campus-dist", "version": env!("CARGO_PKG_VERSION")},
            },
        }),
        limite,
    )?;
    if saludo["result"]["protocolVersion"] != protocolo.as_str() {
        return Err(format!(
            "negoció «{}» y se pidió {protocolo}",
            saludo["result"]["protocolVersion"]
        ));
    }
    let nombre = saludo["result"]["serverInfo"]["name"]
        .as_str()
        .unwrap_or("?")
        .to_owned();
    if !nombre.contains("USC Campus") {
        return Err(format!("se presenta como «{nombre}»"));
    }
    let instrucciones = saludo["result"]["instructions"].as_str().unwrap_or("");
    if instrucciones.is_empty() {
        return Err("el saludo no trae instrucciones".to_owned());
    }
    sesion.notificar(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))?;

    let listado = sesion.peticion(
        &json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}}),
        limite,
    )?;
    let anunciadas: Vec<String> = listado["result"]["tools"]
        .as_array()
        .ok_or_else(|| "tools/list no devolvió una lista".to_owned())?
        .iter()
        .filter_map(|herramienta| herramienta["name"].as_str().map(str::to_owned))
        .collect();
    let esperadas: Vec<String> = HERRAMIENTAS_DEL_PILOTO
        .iter()
        .map(|nombre| (*nombre).to_owned())
        .collect();
    if anunciadas != esperadas {
        return Err(format!(
            "por stdio anuncia [{}] y el contrato dice [{}]",
            anunciadas.join(", "),
            esperadas.join(", ")
        ));
    }

    let llamada = sesion.peticion(
        &json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": caso["herramienta"],
                "arguments": caso["argumentos"],
            },
        }),
        limite,
    )?;
    if llamada["result"]["isError"] != false {
        return Err(format!(
            "la llamada de referencia devolvió error: {llamada}"
        ));
    }
    let devuelto = llamada["result"]["content"][0]["text"]
        .as_str()
        .ok_or_else(|| "la llamada no trae un bloque de texto".to_owned())?;
    let esperado = caso["texto"]
        .as_str()
        .ok_or_else(|| "el dorado no trae el texto del caso".to_owned())?;
    if devuelto != esperado {
        return Err(format!(
            "el texto no es el del oráculo:\n  Rust:   {devuelto}\n  oráculo: {esperado}"
        ));
    }

    for linea in sesion.leidas() {
        if serde_json::from_str::<Value>(linea).is_err() {
            return Err(format!("stdout llevó una línea que no es JSON: {linea}"));
        }
    }
    let lineas = sesion.leidas().len();

    sesion.cerrar_entrada();
    let cierre = Instant::now();
    let estado = sesion.esperar(limite)?;
    if !estado.success() {
        return Err(format!("salió con {estado} al cerrarle la entrada"));
    }
    Ok(format!(
        "protocolo {protocolo}, {lineas} líneas JSON-RPC, cierre limpio en {} ms",
        cierre.elapsed().as_millis()
    ))
}

/// Dónde está el dorado del oráculo si no se dice otra cosa.
#[must_use]
pub(crate) fn fixtures_por_defecto() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("fixtures")
        .join("golden")
        .join("pilot_cases.json")
}
