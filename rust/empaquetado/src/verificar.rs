//! Verificar un artefacto desplegado: manifiesto, hashes, permisos y contrato stdio.
//!
//! Se verifica **la carpeta que ha salido del archivo**, no el archivo en sí: `tar -xf` y
//! `Expand-Archive` son las herramientas que va a usar quien descargue esto, así que el camino que
//! se prueba es el mismo. Que el archivo se pueda descomprimir lo demuestra CI al descomprimirlo.
//!
//! Las comprobaciones no miran el código: hablan con los binarios. Eso incluye el saludo MCP con la
//! revisión negociada, el listado, una llamada comparada con el dorado del oráculo y la salida
//! ordenada al cerrar la entrada — el mismo contrato de `crates/campus-cli/tests/stdio.rs`, que es
//! lo que #44 (el arnés) puede dar por hecho sin volver a montarlo.
//!
//! Cada binario declarado se comprueba uno a uno —hash, tamaño, arquitectura, permiso y versión— y
//! además se comprueba que estén **todos** los del paquete y que no falte ninguno: un artefacto al que
//! le han quitado la CLI tiene que salir en rojo, no pasar con una comprobación menos.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::destinos::{self, Destino, Papel};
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
    /// La carpeta desplegada (`campus-usc-<versión>-<destino>`).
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
    recolector.anotar("manifiesto", comprobar_manifiesto(&documento, destino));
    recolector.anotar(
        "binarios declarados",
        comprobar_declarados(&documento, destino),
    );
    recolector.anotar(
        "ficheros del artefacto",
        comprobar_ficheros(&opciones.directorio, destino),
    );

    // Uno a uno: los que declara el paquete, en su orden.
    for binario in destinos::BINARIOS {
        let nombre = destino.ejecutable(binario);
        let ruta = opciones.directorio.join(&nombre);
        recolector.anotar(
            &format!("sha256 de {nombre}"),
            comprobar_hash(&ruta, &documento, &nombre),
        );
        recolector.anotar(
            &format!("tamaño de {nombre}"),
            comprobar_tamano(&ruta, &documento, &nombre),
        );
        recolector.anotar(
            &format!("arquitectura de {nombre}"),
            comprobar_arquitectura(&ruta, destino),
        );
        recolector.anotar(
            &format!("permiso de ejecución de {nombre}"),
            comprobar_permiso(&ruta),
        );
        recolector.anotar(
            &format!("--version de {nombre}"),
            comprobar_version(&ruta, &version),
        );
    }

    recolector.anotar(
        "SHA256SUMS",
        comprobar_sumas(&opciones.directorio, destino, &documento),
    );

    // El servidor MCP: su anuncio y su contrato por stdio.
    let servidor = opciones
        .directorio
        .join(destino.ejecutable(binario_servidor()));
    recolector.anotar("manifest del servidor", comprobar_herramientas(&servidor));
    recolector.anotar(
        "contrato stdio",
        comprobar_protocolo(&servidor, &documento, &opciones.fixtures, opciones.limite),
    );

    // La CLI: que arranca y contesta lo suyo, que es leer su inventario y nada de red.
    let fuentes = opciones
        .directorio
        .join(destino.ejecutable(binario_fuentes()));
    recolector.anotar(
        "inventario de la CLI de fuentes",
        comprobar_inventario(&fuentes, &version),
    );

    // Y lo que no viaja, que no viaje.
    recolector.anotar(
        "ventana fuera del paquete",
        comprobar_ventana(&opciones.directorio),
    );

    Ok(Informe {
        directorio: opciones.directorio.clone(),
        destino: destino_id,
        version,
        comprobaciones: recolector.comprobaciones,
    })
}

/// El binario del servidor MCP, de la tabla del paquete.
fn binario_servidor() -> destinos::Binario {
    *destinos::BINARIOS
        .iter()
        .find(|binario| binario.papel == Papel::Servidor)
        .expect("la tabla del paquete tiene servidor")
}

/// La CLI de fuentes, de la tabla del paquete.
fn binario_fuentes() -> destinos::Binario {
    *destinos::BINARIOS
        .iter()
        .find(|binario| binario.papel == Papel::Fuentes)
        .expect("la tabla del paquete tiene CLI de fuentes")
}

fn texto(documento: &Value, clave: &str) -> Result<String, String> {
    documento[clave]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("el manifiesto no trae «{clave}» como texto"))
}

/// La entrada del manifiesto para ese ejecutable, si la declara.
fn declarado<'a>(documento: &'a Value, nombre: &str) -> Option<&'a Value> {
    documento["binarios"]
        .as_array()?
        .iter()
        .find(|binario| binario["nombre"].as_str() == Some(nombre))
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
    if documento["nombre"] != destinos::PAQUETE {
        return Err(format!("nombre «{}»", documento["nombre"]));
    }
    if documento["protocolo"] != manifiesto::PROTOCOLO {
        return Err(format!(
            "protocolo «{}» y este verificador habla {}",
            documento["protocolo"],
            manifiesto::PROTOCOLO
        ));
    }
    // Lo que se queda fuera tiene que estar dicho, con su motivo: un artefacto que no lo dice invita
    // a creer que la ventana no existe.
    let fuera = documento["fuera_del_paquete"]
        .as_array()
        .ok_or_else(|| "el manifiesto no dice qué queda fuera del paquete".to_owned())?;
    for excluido in &destinos::FUERA_DEL_PAQUETE {
        let entrada = fuera
            .iter()
            .find(|entrada| entrada["nombre"].as_str() == Some(excluido.nombre))
            .ok_or_else(|| {
                format!(
                    "el manifiesto no declara fuera del paquete «{}»",
                    excluido.nombre
                )
            })?;
        if entrada["motivo"].as_str().unwrap_or("").is_empty() {
            return Err(format!("«{}» está fuera y sin motivo", excluido.nombre));
        }
    }
    let firma = documento["firma"].as_str().unwrap_or("?");
    let notarizacion = documento["notarizacion"].as_str().unwrap_or("?");
    Ok(format!(
        "esquema {}, triple {}, firma {firma}, notarización {notarizacion}, {} fuera",
        manifiesto::ESQUEMA,
        destino.triple,
        fuera.len()
    ))
}

/// Los binarios del manifiesto son exactamente los del paquete, con su hash y su tamaño.
fn comprobar_declarados(documento: &Value, destino: Destino) -> Result<String, String> {
    let lista = documento["binarios"]
        .as_array()
        .ok_or_else(|| "el manifiesto no trae «binarios»".to_owned())?;
    let esperados: Vec<String> = destinos::BINARIOS
        .iter()
        .map(|binario| destino.ejecutable(*binario))
        .collect();
    let declarados: Vec<String> = lista
        .iter()
        .filter_map(|binario| binario["nombre"].as_str().map(str::to_owned))
        .collect();
    if declarados != esperados {
        return Err(format!(
            "el manifiesto declara [{}] y el paquete lleva [{}]",
            declarados.join(", "),
            esperados.join(", ")
        ));
    }
    for binario in lista {
        let nombre = binario["nombre"].as_str().unwrap_or("?");
        let sha256 = binario["sha256"].as_str().unwrap_or("");
        if sha256.len() != 64 || !sha256.chars().all(|caracter| caracter.is_ascii_hexdigit()) {
            return Err(format!("«{nombre}» no trae un sha256 en hexadecimal"));
        }
        if binario["bytes"].as_u64().unwrap_or(0) == 0 {
            return Err(format!("«{nombre}» no trae tamaño"));
        }
        if binario["arquitectura"].as_str().unwrap_or("").is_empty() {
            return Err(format!("«{nombre}» no trae arquitectura"));
        }
    }
    Ok(format!(
        "{} con su sha256: {}",
        lista.len(),
        esperados.join(", ")
    ))
}

fn comprobar_ficheros(directorio: &Path, destino: Destino) -> Result<String, String> {
    let mut obligatorios: Vec<String> = destinos::BINARIOS
        .iter()
        .map(|binario| destino.ejecutable(*binario))
        .collect();
    obligatorios.extend([
        "LEEME.md".to_owned(),
        "artefacto.json".to_owned(),
        "SHA256SUMS".to_owned(),
        destino.instalador().to_owned(),
    ]);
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

fn comprobar_hash(binario: &Path, documento: &Value, nombre: &str) -> Result<String, String> {
    let entrada = declarado(documento, nombre)
        .ok_or_else(|| format!("el manifiesto no declara «{nombre}»"))?;
    let declarada = entrada["sha256"]
        .as_str()
        .ok_or_else(|| format!("«{nombre}» no trae sha256"))?;
    let real = manifiesto::hash_de(binario)?;
    if declarada == real {
        Ok(real)
    } else {
        Err(format!(
            "el manifiesto dice {declarada} y el fichero es {real}"
        ))
    }
}

fn comprobar_tamano(binario: &Path, documento: &Value, nombre: &str) -> Result<String, String> {
    let entrada = declarado(documento, nombre)
        .ok_or_else(|| format!("el manifiesto no declara «{nombre}»"))?;
    let declarado = entrada["bytes"]
        .as_u64()
        .ok_or_else(|| format!("«{nombre}» no trae «bytes»"))?;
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

/// El `SHA256SUMS` lista exactamente los binarios del paquete, con el hash del manifiesto y el real.
fn comprobar_sumas(
    directorio: &Path,
    destino: Destino,
    documento: &Value,
) -> Result<String, String> {
    let ruta = directorio.join("SHA256SUMS");
    let contenido = std::fs::read_to_string(&ruta)
        .map_err(|error| format!("no se pudo leer {}: {error}", ruta.display()))?;
    let lineas: Vec<&str> = contenido
        .lines()
        .map(str::trim_end)
        .filter(|linea| !linea.is_empty())
        .collect();

    let mut fallos = Vec::new();
    let mut vistos = Vec::new();
    for binario in destinos::BINARIOS {
        let nombre = destino.ejecutable(binario);
        let declarada = declarado(documento, &nombre)
            .and_then(|entrada| entrada["sha256"].as_str())
            .ok_or_else(|| format!("el manifiesto no declara «{nombre}»"))?
            .to_owned();
        let esperado = format!("{declarada}  {nombre}");
        if !lineas.iter().any(|linea| *linea == esperado) {
            fallos.push(format!("SHA256SUMS no trae «{esperado}»"));
            continue;
        }
        match manifiesto::hash_de(&directorio.join(&nombre)) {
            Ok(real) if real == declarada => vistos.push(nombre),
            Ok(real) => fallos.push(format!("{nombre}: SHA256SUMS dice {declarada} y es {real}")),
            Err(error) => fallos.push(error),
        }
    }
    // Y nada de más: una línea de un fichero que no viaja es una promesa que no se cumple.
    for linea in &lineas {
        if let Some(nombre) = linea.split_once("  ").map(|(_, nombre)| nombre.trim())
            && !destinos::BINARIOS
                .iter()
                .any(|binario| destino.ejecutable(*binario) == nombre)
        {
            fallos.push(format!("SHA256SUMS menciona «{nombre}», que no viaja"));
        }
    }

    if fallos.is_empty() {
        Ok(format!(
            "{} binarios, declarados y comprobados",
            vistos.len()
        ))
    } else {
        Err(fallos.join("; "))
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

/// La CLI contesta con su inventario: la prueba de que arranca, sin red y sin fixtures.
fn comprobar_inventario(binario: &Path, version: &str) -> Result<String, String> {
    let salida = std::process::Command::new(binario)
        .arg("fuentes")
        .output()
        .map_err(|error| format!("no se pudo ejecutar {}: {error}", binario.display()))?;
    if !salida.status.success() {
        return Err(format!(
            "{} fuentes salió con {}: {}",
            binario.display(),
            salida.status,
            String::from_utf8_lossy(&salida.stderr).trim()
        ));
    }
    let documento: Value = serde_json::from_slice(&salida.stdout)
        .map_err(|error| format!("{} fuentes no devolvió JSON: {error}", binario.display()))?;
    let servidor = documento["servidor"].as_str().unwrap_or("?");
    if servidor != "campus-fuentes" {
        return Err(format!("se presenta como «{servidor}»"));
    }
    let dicha = documento["version"].as_str().unwrap_or("?");
    if dicha != version {
        return Err(format!(
            "la CLI dice versión «{dicha}» y el manifiesto «{version}»"
        ));
    }
    let fuentes = documento["fuentes"].as_array().map_or(0, Vec::len);
    Ok(format!(
        "campus-fuentes {dicha}, {fuentes} fuentes en el inventario"
    ))
}

/// Lo que el paquete dice que no lleva no puede estar dentro.
fn comprobar_ventana(directorio: &Path) -> Result<String, String> {
    let mut dentro = Vec::new();
    for excluido in &destinos::FUERA_DEL_PAQUETE {
        for nombre in [
            excluido.nombre.to_owned(),
            format!("{}.exe", excluido.nombre),
        ] {
            if directorio.join(&nombre).exists() && !dentro.contains(&nombre) {
                dentro.push(nombre);
            }
        }
    }
    if dentro.is_empty() {
        let nombres: Vec<&str> = destinos::FUERA_DEL_PAQUETE
            .iter()
            .map(|excluido| excluido.nombre)
            .collect();
        Ok(format!("no están: {}", nombres.join(", ")))
    } else {
        Err(format!(
            "dentro y no debería: {} — el paquete declara que no viaja",
            dentro.join(", ")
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

#[cfg(test)]
mod tests {
    use super::*;

    fn documento() -> Value {
        json!({
            "esquema": manifiesto::ESQUEMA,
            "nombre": destinos::PAQUETE,
            "version": "0.1.0",
            "destino": "macos-arm64",
            "triple": "aarch64-apple-darwin",
            "protocolo": manifiesto::PROTOCOLO,
            "firma": "sin_firmar",
            "notarizacion": "no",
            "binarios": [
                {"nombre": "campus-mcp-rs", "papel": "servidor-mcp", "sha256": "00".repeat(32), "bytes": 10, "arquitectura": "Mach-O arm64"},
                {"nombre": "campus-fuentes", "papel": "cli-fuentes", "sha256": "11".repeat(32), "bytes": 5, "arquitectura": "Mach-O arm64"},
            ],
            "fuera_del_paquete": [{"nombre": "campus-usc-ui", "motivo": "la ventana no se reparte todavía"}],
        })
    }

    fn macos() -> Destino {
        destinos::buscar("macos-arm64").expect("macos-arm64")
    }

    #[test]
    fn el_manifiesto_con_los_dos_binarios_pasa() {
        assert!(comprobar_manifiesto(&documento(), macos()).is_ok());
        assert!(comprobar_declarados(&documento(), macos()).is_ok());
    }

    #[test]
    fn un_manifiesto_de_un_solo_binario_no_pasa() {
        let mut documento = documento();
        documento["binarios"] = json!([
            {"nombre": "campus-mcp-rs", "papel": "servidor-mcp", "sha256": "00".repeat(32), "bytes": 10, "arquitectura": "Mach-O arm64"}
        ]);
        let error = comprobar_declarados(&documento, macos()).expect_err("tiene que fallar");
        assert!(error.contains("campus-fuentes"), "{error}");
    }

    #[test]
    fn un_manifiesto_que_no_dice_que_la_ventana_se_queda_fuera_no_pasa() {
        let mut documento = documento();
        documento["fuera_del_paquete"] = json!([]);
        let error = comprobar_manifiesto(&documento, macos()).expect_err("tiene que fallar");
        assert!(error.contains("campus-usc-ui"), "{error}");

        let mut documento = self::documento();
        documento["fuera_del_paquete"] = json!([{"nombre": "campus-usc-ui", "motivo": ""}]);
        let error = comprobar_manifiesto(&documento, macos()).expect_err("tiene que fallar");
        assert!(error.contains("sin motivo"), "{error}");
    }
}
