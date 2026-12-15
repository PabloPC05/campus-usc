//! Verificar un artefacto desplegado: manifiesto, componentes, herramientas y contrato stdio.
//!
//! Se verifica **la carpeta que ha salido del archivo**, no el archivo en sí: `tar -xf` y
//! `Expand-Archive` son las herramientas que va a usar quien descargue esto, así que el camino que
//! se prueba es el mismo. Que el archivo se pueda descomprimir lo demuestra CI al descomprimirlo.
//!
//! Las comprobaciones no miran el código: hablan con los binarios. Y no comparan con listas escritas
//! aquí dentro: el universo de herramientas es el **inventario del oráculo**
//! (`rust/fixtures/golden/tools_manifest.json`), y lo que este artefacto declara se lee de su propio
//! campo `herramientas`, que se escribió al empaquetar desde lo que el binario anuncia. Así el
//! verificador no puede ni aprobar una lista inventada ni anunciar herramientas que no existen.
//!
//! Cada comprobación tiene nombre y detalle porque un «2 fallos» sin nombres no se puede arreglar.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::destinos::{self, Destino};
use crate::inventario::Inventario;
use crate::manifiesto;
use crate::proceso::{self, Hijos};
use crate::stdio::Sesion;

/// Las anotaciones de `tools/list` que compara el verificador, con los nombres del contrato.
///
/// No se inventan: si el binario no las anuncia, el detalle lo dice y no se comparan.
const ANOTACIONES: [&str; 4] = [
    "readOnlyHint",
    "destructiveHint",
    "idempotentHint",
    "openWorldHint",
];

/// Qué verificar, con cuánta paciencia y contra qué inventario.
#[derive(Debug)]
pub(crate) struct Opciones {
    /// La carpeta desplegada (`campus-usc-mcp-<versión>-<destino>`).
    pub directorio: PathBuf,
    /// El dorado del oráculo con el caso de referencia.
    pub fixtures: PathBuf,
    /// El inventario del oráculo: la lista de herramientas que existen.
    pub inventario: PathBuf,
    /// Cuánto se espera a cada respuesta de los binarios.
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

/// Lo que se pudo leer del inventario del oráculo.
#[derive(Debug)]
pub(crate) struct ResumenDelInventario {
    /// La ruta que se intentó leer.
    pub ruta: String,
    /// Cuántas herramientas tiene: la `M` del «N de M».
    pub herramientas: usize,
    /// Por qué no se pudo usar, si no se pudo.
    pub error: Option<String>,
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
    /// El inventario contra el que se comprobó.
    pub inventario: ResumenDelInventario,
    /// Cuántas herramientas anunció el binario por stdio, si se llegó a saber.
    pub anunciadas: Option<usize>,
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
        let mut lineas = vec![
            format!(
                "· {} (destino {}, versión {})",
                self.directorio.display(),
                self.destino,
                self.version
            ),
            format!(
                "· inventario del oráculo: {} ({} herramientas{})",
                self.inventario.ruta,
                self.inventario.herramientas,
                match &self.inventario.error {
                    Some(error) => format!("; {error}"),
                    None => String::new(),
                }
            ),
        ];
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
            "inventario": {
                "ruta": self.inventario.ruta,
                "herramientas": self.inventario.herramientas,
                "error": self.inventario.error,
            },
            "herramientas_anunciadas": self.anunciadas,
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

/// Un componente declarado en `componentes`, ya con la forma del esquema.
#[derive(Clone, Debug)]
struct Componente {
    /// Su nombre, sin `.exe` y sin carpeta.
    nombre: String,
    /// Su ruta relativa a la raíz del artefacto.
    archivo: String,
    /// Para qué sirve: `mcp-cli` o `ui`.
    rol: String,
    /// El sha256 que el manifiesto declara.
    sha256: String,
    /// El tamaño que el manifiesto declara.
    bytes: u64,
    /// La arquitectura que el manifiesto declara.
    arquitectura: String,
    /// El modo POSIX que el manifiesto declara.
    modo: u32,
}

impl Componente {
    /// Lee una entrada de `componentes` o dice qué campo falta.
    fn leer(entrada: &Value) -> Result<Self, String> {
        let nombre =
            texto_de(entrada, "nombre").map_err(|error| format!("{error} (componente)"))?;
        let archivo = texto_de(entrada, "archivo").map_err(|error| format!("{nombre}: {error}"))?;
        let rol = texto_de(entrada, "rol").map_err(|error| format!("{archivo}: {error}"))?;
        let sha256 = texto_de(entrada, "sha256").map_err(|error| format!("{archivo}: {error}"))?;
        let arquitectura =
            texto_de(entrada, "arquitectura").map_err(|error| format!("{archivo}: {error}"))?;
        let bytes = entrada["bytes"]
            .as_u64()
            .ok_or_else(|| format!("{archivo}: el manifiesto no trae «bytes» como número"))?;
        let modo = entrada["modo"]
            .as_str()
            .ok_or_else(|| format!("{archivo}: el manifiesto no trae «modo» como texto octal"))
            .and_then(|texto| {
                u32::from_str_radix(texto.trim_start_matches("0o"), 8)
                    .map_err(|error| format!("{archivo}: «modo» no es octal ({error})"))
            })?;
        Ok(Self {
            nombre,
            archivo,
            rol,
            sha256,
            bytes,
            arquitectura,
            modo,
        })
    }

    /// Dónde está el fichero dentro del artefacto desplegado.
    fn ruta(&self, directorio: &Path) -> PathBuf {
        directorio.join(&self.archivo)
    }
}

/// El texto de un campo del manifiesto.
fn texto_de(documento: &Value, clave: &str) -> Result<String, String> {
    documento[clave]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("el manifiesto no trae «{clave}» como texto"))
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
/// comprobando daría un informe con pinta de bueno. Todo lo demás —incluido un inventario ausente—
/// se anota como fallo.
pub(crate) fn ejecutar(opciones: &Opciones) -> Result<Informe, String> {
    let ruta_manifiesto = opciones.directorio.join("artefacto.json");
    if !ruta_manifiesto.is_file() {
        return Err(format!(
            "{} no tiene artefacto.json: no parece un artefacto desplegado",
            opciones.directorio.display()
        ));
    }
    let documento = manifiesto::leer(&ruta_manifiesto)?;
    let destino_id = texto_de(&documento, "destino")?;
    let destino = destinos::buscar(&destino_id).ok_or_else(|| {
        format!(
            "«{destino_id}» no es un destino conocido: {}",
            ruta_manifiesto.display()
        )
    })?;
    Ok(Verificacion::nueva(opciones, documento, destino).informe())
}

/// Una verificación en marcha: el manifiesto ya leído y las comprobaciones que se van anotando.
#[derive(Debug)]
struct Verificacion<'a> {
    opciones: &'a Opciones,
    documento: Value,
    destino: Destino,
    version: String,
    componentes: Result<Vec<Componente>, String>,
    inventario: Result<Inventario, String>,
    recolector: Recolector,
    anunciadas: Option<usize>,
}

impl<'a> Verificacion<'a> {
    /// Arma la verificación leyendo lo que se puede leer de una vez: los componentes y el inventario.
    fn nueva(opciones: &'a Opciones, documento: Value, destino: Destino) -> Self {
        let version = texto_de(&documento, "version").unwrap_or_else(|_| "?".to_owned());
        let componentes = componentes_declarados(&documento);
        let inventario = Inventario::leer(&opciones.inventario);
        Self {
            opciones,
            documento,
            destino,
            version,
            componentes,
            inventario,
            recolector: Recolector::default(),
            anunciadas: None,
        }
    }

    /// Pasa por todas las comprobaciones, en orden, y devuelve el informe.
    fn informe(mut self) -> Informe {
        self.comprobar_manifiesto();
        self.comprobar_ficheros();
        self.comprobar_componentes();
        self.comprobar_sumas();
        self.comprobar_version_del_mcp();
        self.comprobar_manifest_de_la_cli();
        self.comprobar_version_de_la_ventana();
        self.comprobar_resumen_de_la_ventana();
        self.comprobar_inventario();
        self.comprobar_protocolo();
        Informe {
            directorio: self.opciones.directorio.clone(),
            destino: self.destino.id.to_owned(),
            version: self.version,
            inventario: ResumenDelInventario {
                ruta: self.opciones.inventario.display().to_string(),
                herramientas: self.inventario.as_ref().map_or(0, Inventario::total),
                error: self.inventario.as_ref().err().cloned(),
            },
            anunciadas: self.anunciadas,
            comprobaciones: self.recolector.comprobaciones,
        }
    }

    /// El manifiesto dice lo que este verificador sabe leer.
    fn comprobar_manifiesto(&mut self) {
        let resultado = revisar_manifiesto(&self.documento, self.destino, &self.componentes);
        self.recolector.anotar("manifiesto", resultado);
    }

    /// Los ficheros de texto y los instaladores que el artefacto tiene que traer.
    fn comprobar_ficheros(&mut self) {
        let componentes = self.componentes.clone();
        let resultado = revisar_ficheros(&self.opciones.directorio, self.destino, &componentes);
        self.recolector.anotar("ficheros del artefacto", resultado);
    }

    /// Recorre el array `componentes`: nada se supone sobre cuántos hay ni cómo se llaman.
    fn comprobar_componentes(&mut self) {
        let declarados = match self.componentes.clone() {
            Err(fallo) => {
                self.recolector.anotar("componentes", Err(fallo));
                return;
            }
            Ok(componentes) if componentes.is_empty() => {
                self.recolector
                    .anotar("componentes", Err("el array está vacío".to_owned()));
                return;
            }
            Ok(componentes) => componentes,
        };
        let detalle: Vec<String> = declarados
            .iter()
            .map(|componente| format!("{} ({})", componente.archivo, componente.rol))
            .collect();
        self.recolector.anotar(
            "componentes",
            Ok(format!("{}: {}", declarados.len(), detalle.join(", "))),
        );
        for componente in &declarados {
            let nombre = format!("fichero de {}", componente.archivo);
            let resultado = medir_fichero(&componente.ruta(&self.opciones.directorio), componente);
            self.recolector.anotar(&nombre, resultado);
            let nombre = format!("arquitectura de {}", componente.archivo);
            let resultado = medir_arquitectura(
                &componente.ruta(&self.opciones.directorio),
                componente,
                self.destino,
            );
            self.recolector.anotar(&nombre, resultado);
            let nombre = format!("modo de {}", componente.archivo);
            let resultado = medir_modo(&componente.ruta(&self.opciones.directorio), componente);
            self.recolector.anotar(&nombre, resultado);
            // Punto de extensión: aquí entran las comprobaciones de los manifiestos de cliente.
            if let Some(comprobacion) = comprobar_cliente(componente, &self.opciones.directorio) {
                self.recolector.comprobaciones.push(comprobacion);
            }
        }
    }

    /// `SHA256SUMS`, línea a línea contra los ficheros.
    fn comprobar_sumas(&mut self) {
        let resultado = self.leer_sumas();
        self.recolector.anotar("SHA256SUMS", resultado);
    }

    fn leer_sumas(&self) -> Result<String, String> {
        let declarados = self
            .componentes
            .as_ref()
            .map_err(|fallo| format!("sin componentes no hay sumas que comprobar: {fallo}"))?;
        let ruta = self.opciones.directorio.join("SHA256SUMS");
        let contenido = std::fs::read_to_string(&ruta)
            .map_err(|error| format!("no se pudo leer {}: {error}", ruta.display()))?;
        let mut vistas = Vec::new();
        for (numero, linea) in contenido.lines().enumerate() {
            let linea = linea.trim_end();
            if linea.is_empty() {
                continue;
            }
            let (suma, archivo) = linea.split_once("  ").ok_or_else(|| {
                format!(
                    "la línea {} de {} no es «<sha256>  <ruta>»: «{linea}»",
                    numero + 1,
                    ruta.display()
                )
            })?;
            let componente = declarados
                .iter()
                .find(|componente| componente.archivo == archivo)
                .ok_or_else(|| {
                    format!(
                        "{} suma «{archivo}», que no es un componente del manifiesto",
                        ruta.display()
                    )
                })?;
            let real = manifiesto::hash_de(&self.opciones.directorio.join(&componente.archivo))?;
            if suma != real {
                return Err(format!(
                    "{archivo}: la suma dice {suma} y el fichero es {real}"
                ));
            }
            if suma != componente.sha256 {
                return Err(format!(
                    "{archivo}: la suma dice {suma} y el manifiesto {}",
                    componente.sha256
                ));
            }
            vistas.push(archivo.to_owned());
        }
        let mut faltan = Vec::new();
        for componente in declarados {
            if !vistas.contains(&componente.archivo) {
                faltan.push(componente.archivo.clone());
            }
        }
        if !faltan.is_empty() {
            return Err(format!(
                "no están en {}: {}",
                ruta.display(),
                faltan.join(", ")
            ));
        }
        Ok(format!(
            "{} líneas, todas comprobadas contra los ficheros",
            vistas.len()
        ))
    }

    /// La versión que anuncia el componente que habla MCP.
    fn comprobar_version_del_mcp(&mut self) {
        let resultado = self.version_del_mcp();
        self.recolector
            .anotar(&format!("--version ({})", manifiesto::ROL_MCP), resultado);
    }

    fn version_del_mcp(&self) -> Result<String, String> {
        let componente = self.componente_con_rol(manifiesto::ROL_MCP)?;
        let real =
            crate::empaquetar::version_del_binario(&componente.ruta(&self.opciones.directorio))?;
        if real == self.version {
            Ok(real)
        } else {
            Err(format!(
                "el binario dice «{real}» y el manifiesto «{}»",
                self.version
            ))
        }
    }

    /// La CLI del mismo binario imprime el mismo conjunto de nombres que el manifiesto.
    fn comprobar_manifest_de_la_cli(&mut self) {
        let resultado = self.nombres_de_la_cli();
        self.recolector
            .anotar(&format!("manifest ({})", manifiesto::ROL_MCP), resultado);
    }

    fn nombres_de_la_cli(&self) -> Result<String, String> {
        let componente = self.componente_con_rol(manifiesto::ROL_MCP)?;
        let salida = proceso::ejecutar(
            &componente.ruta(&self.opciones.directorio),
            &["manifest"],
            &[],
            self.opciones.limite,
        )?;
        if !salida.exito {
            return Err(format!(
                "«manifest» salió con {}: {}",
                proceso::codigo_texto(&salida),
                salida.stderr.trim()
            ));
        }
        let documento: Value = serde_json::from_str(&salida.stdout)
            .map_err(|error| format!("«manifest» no imprime JSON: {error}"))?;
        let lista = documento["tools"]
            .as_array()
            .ok_or_else(|| "«manifest» no trae la lista de herramientas".to_owned())?;
        let mut nombres = Vec::with_capacity(lista.len());
        for herramienta in lista {
            let nombre = herramienta["name"].as_str().ok_or_else(|| {
                format!("«manifest» trae una herramienta sin nombre: {herramienta}")
            })?;
            nombres.push(nombre.to_owned());
        }
        let declaradas = self.declaradas()?;
        if nombres == declaradas {
            Ok(format!(
                "{} nombres, los mismos del manifiesto: {}",
                nombres.len(),
                nombres.join(", ")
            ))
        } else if mismo_conjunto(&nombres, &declaradas) {
            Err(format!(
                "el mismo conjunto en otro orden: la CLI dice [{}] y el manifiesto [{}]",
                nombres.join(", "),
                declaradas.join(", ")
            ))
        } else {
            Err(format!(
                "la CLI dice [{}] y el manifiesto [{}]",
                nombres.join(", "),
                declaradas.join(", ")
            ))
        }
    }

    /// La ventana dice su nombre y la versión del manifiesto.
    fn comprobar_version_de_la_ventana(&mut self) {
        let resultado = self.version_de_la_ventana();
        self.recolector
            .anotar(&format!("--version ({})", manifiesto::ROL_UI), resultado);
    }

    fn version_de_la_ventana(&self) -> Result<String, String> {
        let componente = self.componente_con_rol(manifiesto::ROL_UI)?;
        let esperado = format!("{} {}", componente.nombre, self.version);
        let salida = proceso::ejecutar(
            &componente.ruta(&self.opciones.directorio),
            &["--version"],
            &[],
            self.opciones.limite,
        )?;
        if !salida.exito {
            return Err(format!(
                "«--version» salió con {}: {}",
                proceso::codigo_texto(&salida),
                salida.stderr.trim()
            ));
        }
        let dice = salida.stdout.trim();
        if dice == esperado {
            Ok(dice.to_owned())
        } else {
            Err(format!("dice «{dice}» y se esperaba «{esperado}»"))
        }
    }

    /// La ventana se puede pedir sin pantalla, y entonces contesta en texto y no abre nada.
    fn comprobar_resumen_de_la_ventana(&mut self) {
        let resultado = self.resumen_de_la_ventana();
        self.recolector
            .anotar(&format!("--resumen ({})", manifiesto::ROL_UI), resultado);
    }

    fn resumen_de_la_ventana(&self) -> Result<String, String> {
        let componente = self.componente_con_rol(manifiesto::ROL_UI)?;
        let salida = proceso::ejecutar(
            &componente.ruta(&self.opciones.directorio),
            &["--resumen"],
            &["DISPLAY", "WAYLAND_DISPLAY"],
            self.opciones.limite,
        )?;
        let mut fallos = Vec::new();
        if !salida.exito {
            fallos.push(format!(
                "salió con {}: {}",
                proceso::codigo_texto(&salida),
                salida.stderr.trim()
            ));
        }
        let texto = salida.stdout;
        let minusculas = texto.to_lowercase();
        if texto.trim().is_empty() {
            fallos.push("no imprimió nada".to_owned());
        }
        for (clave, etiqueta) in [
            ("campus virtual", "el Campus Virtual"),
            ("correo de la usc", "el correo de la USC"),
        ] {
            if !minusculas.contains(clave) {
                fallos.push(format!("no menciona {etiqueta}"));
            }
        }
        if let Hijos::Quedan(pids) = &salida.hijos {
            let lista: Vec<String> = pids.iter().map(u32::to_string).collect();
            fallos.push(format!(
                "deja {} procesos hijo vivos después de salir ({})",
                pids.len(),
                lista.join(", ")
            ));
        }
        let hijos = match &salida.hijos {
            Hijos::Ninguno => "no deja procesos hijo".to_owned(),
            Hijos::Quedan(_) => "deja procesos hijo".to_owned(),
            Hijos::NoSePudoMirar(motivo) => {
                format!("no se pudo mirar si deja procesos hijo: {motivo}")
            }
        };
        if !fallos.is_empty() {
            return Err(fallos.join("; "));
        }
        Ok(format!(
            "salió con 0 sin DISPLAY ni WAYLAND_DISPLAY, {} caracteres, nombra el Campus Virtual y el \
             correo de la USC, y {hijos}",
            texto.trim().chars().count()
        ))
    }

    /// El inventario del oráculo se pudo leer y no está vacío.
    fn comprobar_inventario(&mut self) {
        let resultado = match &self.inventario {
            Err(fallo) => Err(fallo.clone()),
            Ok(inventario) if inventario.total() == 0 => Err(format!(
                "{} no trae ninguna herramienta: no hay inventario contra el que comprobar",
                inventario.ruta().display()
            )),
            Ok(inventario) => Ok(format!(
                "{} herramientas en {}",
                inventario.total(),
                inventario.ruta().display()
            )),
        };
        self.recolector.anotar("inventario del oráculo", resultado);
    }

    /// El contrato stdio, en una sola conversación: `tools/list`, la llamada de referencia y el
    /// cierre con EOF. De ahí salen varias comprobaciones con nombre.
    fn comprobar_protocolo(&mut self) {
        let caso = match self.caso_de_referencia() {
            Err(fallo) => {
                for nombre in nombres_del_protocolo() {
                    self.recolector.anotar(nombre, Err(fallo.clone()));
                }
                return;
            }
            Ok(par) => par,
        };
        let protocolo = texto_de(&self.documento, "protocolo")
            .unwrap_or_else(|_| manifiesto::PROTOCOLO.to_owned());
        let conversacion = match self.componente_con_rol(manifiesto::ROL_MCP) {
            Err(fallo) => Conversacion::sin_sesion(fallo),
            Ok(componente) => conversar(
                &componente.ruta(&self.opciones.directorio),
                &protocolo,
                &caso.0,
                &caso.1,
                self.opciones.limite,
            ),
        };
        self.recolector
            .anotar("saludo (initialize)", conversacion.saludo);
        let listado = match conversacion.listado {
            Err(fallo) => {
                for nombre in ["tools/list", "herramientas en el inventario", "annotations"] {
                    self.recolector
                        .anotar(nombre, Err(format!("sin tools/list: {fallo}")));
                }
                self.recolector
                    .anotar("llamada de referencia", conversacion.llamada);
                self.recolector
                    .anotar("cierre de la entrada", conversacion.cierre);
                return;
            }
            Ok(listado) => listado,
        };
        self.anunciadas = Some(listado.len());
        let resultado = self.comparar_listado(&listado);
        self.recolector.anotar("tools/list", resultado);
        let resultado = self.comprobar_anunciadas_en_el_inventario(&listado);
        self.recolector
            .anotar("herramientas en el inventario", resultado);
        let resultado = self.comparar_anotaciones(&listado);
        self.recolector.anotar("annotations", resultado);
        self.recolector
            .anotar("llamada de referencia", conversacion.llamada);
        self.recolector
            .anotar("cierre de la entrada", conversacion.cierre);
    }

    /// `tools/list` por stdio tiene que decir lo mismo que el campo `herramientas` del manifiesto,
    /// en el mismo orden.
    fn comparar_listado(&self, listado: &[Value]) -> Result<String, String> {
        let anunciadas = nombres(listado)?;
        let declaradas = self.declaradas()?;
        if anunciadas == declaradas {
            Ok(format!(
                "{} nombres, en el orden del manifiesto: {}",
                anunciadas.len(),
                anunciadas.join(", ")
            ))
        } else if mismo_conjunto(&anunciadas, &declaradas) {
            Err(format!(
                "el mismo conjunto en otro orden: por stdio [{}] y el manifiesto [{}]",
                anunciadas.join(", "),
                declaradas.join(", ")
            ))
        } else {
            Err(format!(
                "por stdio [{}] y el manifiesto [{}]",
                anunciadas.join(", "),
                declaradas.join(", ")
            ))
        }
    }

    /// Toda herramienta anunciada existe en el inventario del oráculo, y se dice el recuento.
    fn comprobar_anunciadas_en_el_inventario(&self, listado: &[Value]) -> Result<String, String> {
        let inventario = self.inventario.as_ref().map_err(|fallo| {
            format!("sin inventario no se puede comprobar que nada sea inventado: {fallo}")
        })?;
        if inventario.total() == 0 {
            return Err(format!(
                "{} no trae ninguna herramienta: no hay contra qué comprobar",
                inventario.ruta().display()
            ));
        }
        let anunciadas = nombres(listado)?;
        if anunciadas.is_empty() {
            return Err(format!(
                "el binario no anunció ninguna herramienta y el inventario tiene {}",
                inventario.total()
            ));
        }
        let faltan: Vec<&str> = anunciadas
            .iter()
            .map(String::as_str)
            .filter(|nombre| !inventario.contiene(nombre))
            .collect();
        if !faltan.is_empty() {
            return Err(format!(
                "{} de {} del inventario del oráculo; no están en él: {}",
                anunciadas.len() - faltan.len(),
                inventario.total(),
                faltan.join(", ")
            ));
        }
        Ok(format!(
            "{} de {} del inventario del oráculo",
            anunciadas.len(),
            inventario.total()
        ))
    }

    /// Si el binario anuncia `annotations`, coinciden con las del inventario. Si no las anuncia, se
    /// dice; no se inventan.
    fn comparar_anotaciones(&self, listado: &[Value]) -> Result<String, String> {
        let inventario = self.inventario.as_ref().map_err(|fallo| {
            format!("sin inventario no se pueden comparar las anotaciones: {fallo}")
        })?;
        let mut comparadas = 0_usize;
        let mut sin_anotaciones = Vec::new();
        let mut sin_inventario = Vec::new();
        let mut discrepancias = Vec::new();
        for herramienta in listado {
            let Some(nombre) = herramienta["name"].as_str() else {
                continue;
            };
            let Some(anunciadas) = herramienta
                .get("annotations")
                .filter(|valor| !valor.is_null())
            else {
                sin_anotaciones.push(nombre.to_owned());
                continue;
            };
            let Some(del_inventario) = inventario.anotaciones(nombre) else {
                sin_inventario.push(nombre.to_owned());
                continue;
            };
            comparadas += 1;
            for clave in ANOTACIONES {
                match (
                    anunciadas.get(clave).and_then(Value::as_bool),
                    del_inventario.get(clave).and_then(Value::as_bool),
                ) {
                    (Some(suya), Some(esperada)) if suya != esperada => discrepancias.push(
                        format!("{nombre}: {clave} es {suya} y el inventario dice {esperada}"),
                    ),
                    (Some(_), None) => {
                        discrepancias.push(format!("{nombre}: el inventario no trae {clave}"));
                    }
                    _ => {}
                }
            }
        }
        if !discrepancias.is_empty() {
            return Err(discrepancias.join("; "));
        }
        let mut partes = Vec::new();
        if comparadas > 0 {
            partes.push(format!(
                "{comparadas} de {} con las annotations del inventario coincidentes ({})",
                listado.len(),
                ANOTACIONES.join(", ")
            ));
        }
        if !sin_anotaciones.is_empty() {
            partes.push(format!(
                "{} sin annotations, no se comparan: {}",
                sin_anotaciones.len(),
                sin_anotaciones.join(", ")
            ));
        }
        if !sin_inventario.is_empty() {
            partes.push(format!(
                "{} no están en el inventario, no se comparan: {}",
                sin_inventario.len(),
                sin_inventario.join(", ")
            ));
        }
        if partes.is_empty() {
            partes.push(
                "el binario no anunció ninguna herramienta: no hay annotations que comparar"
                    .to_owned(),
            );
        }
        Ok(partes.join("; "))
    }

    /// El caso de referencia del dorado y el entorno con el que se llama.
    fn caso_de_referencia(&self) -> Result<(Value, Vec<(String, String)>), String> {
        let dorado = manifiesto::leer(&self.opciones.fixtures)?;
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
                    self.opciones.fixtures.display()
                )
            })?
            .clone();
        let mut entorno = Vec::new();
        if let Some(ahora) = dorado["ahora"].as_i64() {
            entorno.push(("CAMPUS_USC_RS_AHORA".to_owned(), ahora.to_string()));
        }
        Ok((caso, entorno))
    }

    /// Las herramientas que declara el manifiesto, en su orden.
    fn declaradas(&self) -> Result<Vec<String>, String> {
        let lista = self.documento["herramientas"]
            .as_array()
            .ok_or_else(|| "el manifiesto no trae «herramientas» como lista".to_owned())?;
        let mut nombres = Vec::with_capacity(lista.len());
        for entrada in lista {
            let nombre = entrada.as_str().ok_or_else(|| {
                format!("«herramientas» trae una entrada que no es texto: {entrada}")
            })?;
            nombres.push(nombre.to_owned());
        }
        Ok(nombres)
    }

    /// El componente que declara este rol.
    fn componente_con_rol(&self, rol: &str) -> Result<&Componente, String> {
        let componentes = self
            .componentes
            .as_ref()
            .map_err(|fallo| format!("sin componentes legibles: {fallo}"))?;
        componentes
            .iter()
            .find(|componente| componente.rol == rol)
            .ok_or_else(|| format!("el manifiesto no declara ningún componente con rol «{rol}»"))
    }
}

/// Punto de extensión: las comprobaciones de los manifiestos de cliente.
///
/// Hoy devuelve `None` y no emite nada. El día que el artefacto lleve un manifiesto de cliente
/// (`.mcpb`, `mcp.json`) y haya que comprobar que apunta al ejecutable que el componente declara,
/// esto es el sitio: se rellena el cuerpo y el recorrido de `componentes` ya lo llama. No hace falta
/// tocar `ejecutar`, ni el informe, ni las pruebas de este crate.
fn comprobar_cliente(_componente: &Componente, _directorio: &Path) -> Option<Comprobacion> {
    None
}

/// Los nombres de las comprobaciones que salen de la conversación por stdio.
fn nombres_del_protocolo() -> [&'static str; 6] {
    [
        "saludo (initialize)",
        "tools/list",
        "herramientas en el inventario",
        "annotations",
        "llamada de referencia",
        "cierre de la entrada",
    ]
}

/// Los componentes que declara el manifiesto, o qué le pasa al array.
fn componentes_declarados(documento: &Value) -> Result<Vec<Componente>, String> {
    let lista = documento["componentes"]
        .as_array()
        .ok_or_else(|| "el manifiesto no trae «componentes» como lista".to_owned())?;
    let mut componentes = Vec::with_capacity(lista.len());
    for entrada in lista {
        componentes.push(Componente::leer(entrada)?);
    }
    Ok(componentes)
}

/// Los nombres de las herramientas de `tools/list`, en su orden.
fn nombres(listado: &[Value]) -> Result<Vec<String>, String> {
    let mut nombres = Vec::with_capacity(listado.len());
    for herramienta in listado {
        let nombre = herramienta["name"]
            .as_str()
            .ok_or_else(|| format!("tools/list trae una entrada sin nombre: {herramienta}"))?;
        nombres.push(nombre.to_owned());
    }
    Ok(nombres)
}

/// Si las dos listas tienen los mismos nombres, aunque el orden cambie.
fn mismo_conjunto(uno: &[String], otro: &[String]) -> bool {
    if uno.len() != otro.len() {
        return false;
    }
    let mut uno_ordenado = uno.to_vec();
    uno_ordenado.sort();
    let mut otro_ordenado = otro.to_vec();
    otro_ordenado.sort();
    uno_ordenado == otro_ordenado
}

/// El manifiesto, campo a campo. El nombre del binario vive en `componentes`, no aquí.
fn revisar_manifiesto(
    documento: &Value,
    destino: Destino,
    componentes: &Result<Vec<Componente>, String>,
) -> Result<String, String> {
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
    if documento["protocolo"] != manifiesto::PROTOCOLO {
        return Err(format!(
            "protocolo «{}» y este verificador habla {}",
            documento["protocolo"],
            manifiesto::PROTOCOLO
        ));
    }
    let principal = componentes.as_ref().ok().and_then(|declarados| {
        declarados
            .iter()
            .find(|componente| componente.rol == manifiesto::ROL_MCP)
    });
    let Some(principal) = principal else {
        return Err(format!(
            "no declara ningún componente con rol {}",
            manifiesto::ROL_MCP
        ));
    };
    // Los tres nombres de nivel de artefacto siguen describiendo el componente principal: son los
    // que leen los verificadores anteriores al esquema 2 y no pueden apuntar a otro.
    if documento["contenido"] != principal.archivo.as_str() {
        return Err(format!(
            "«contenido» es «{}» y el componente {} está en «{}»",
            documento["contenido"],
            manifiesto::ROL_MCP,
            principal.archivo
        ));
    }
    if documento["sha256"] != principal.sha256.as_str() {
        return Err(format!(
            "«sha256» es «{}» y el de {} es «{}»",
            documento["sha256"], principal.archivo, principal.sha256
        ));
    }
    if documento["bytes"].as_u64() != Some(principal.bytes) {
        return Err(format!(
            "«bytes» dice {} y {} tiene {}",
            documento["bytes"], principal.archivo, principal.bytes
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

/// Los ficheros que tienen que estar, contando los componentes declarados.
fn revisar_ficheros(
    directorio: &Path,
    destino: Destino,
    componentes: &Result<Vec<Componente>, String>,
) -> Result<String, String> {
    let mut obligatorios = match componentes {
        Ok(componentes) => componentes
            .iter()
            .map(|componente| componente.archivo.clone())
            .collect::<Vec<String>>(),
        Err(fallo) => return Err(format!("sin componentes no se sabe qué buscar: {fallo}")),
    };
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

/// El fichero del componente: existe, y sus bytes y su sha256 son los declarados.
fn medir_fichero(ruta: &Path, componente: &Componente) -> Result<String, String> {
    let meta = std::fs::metadata(ruta)
        .map_err(|error| format!("no se pudo leer {}: {error}", ruta.display()))?;
    if !meta.is_file() {
        return Err(format!("{} no es un fichero", ruta.display()));
    }
    let real = meta.len();
    let suma = manifiesto::hash_de(ruta)?;
    let mut fallos = Vec::new();
    if real != componente.bytes {
        fallos.push(format!(
            "el manifiesto dice {} bytes y el fichero tiene {real}",
            componente.bytes
        ));
    }
    if suma != componente.sha256 {
        fallos.push(format!(
            "el manifiesto dice sha256 {} y el fichero es {suma}",
            componente.sha256
        ));
    }
    if fallos.is_empty() {
        Ok(format!("{real} bytes, sha256 {suma}"))
    } else {
        Err(fallos.join("; "))
    }
}

/// La arquitectura se lee del fichero y se compara con el destino, no con el manifiesto.
fn medir_arquitectura(
    ruta: &Path,
    componente: &Componente,
    destino: Destino,
) -> Result<String, String> {
    let bytes = std::fs::read(ruta)
        .map_err(|error| format!("no se pudo leer {}: {error}", ruta.display()))?;
    let descripcion = crate::binario::describir(&bytes)?;
    let medida = crate::binario::comprobar(&descripcion, destino)?;
    if componente.arquitectura != medida {
        return Err(format!(
            "el manifiesto declara «{}» y el fichero es «{medida}»",
            componente.arquitectura
        ));
    }
    Ok(medida)
}

#[cfg(unix)]
fn medir_modo(ruta: &Path, componente: &Componente) -> Result<String, String> {
    use std::os::unix::fs::PermissionsExt;
    let modo = std::fs::metadata(ruta)
        .map_err(|error| format!("no se pudo leer {}: {error}", ruta.display()))?
        .permissions()
        .mode()
        & 0o777;
    if modo != componente.modo {
        return Err(format!(
            "el manifiesto declara {:04o} y el fichero tiene {modo:04o}",
            componente.modo
        ));
    }
    if modo & 0o111 == 0 {
        return Err(format!(
            "{modo:04o}: sin bit de ejecución, el cliente no podría arrancarlo"
        ));
    }
    Ok(format!("{modo:04o}"))
}

#[cfg(not(unix))]
fn medir_modo(_ruta: &Path, componente: &Componente) -> Result<String, String> {
    // El modo viaja en el manifiesto para quien descomprima en Unix; aquí no hay bits que mirar.
    let _ = componente.modo;
    Ok("no aplica: este sistema no tiene bits de permiso".to_owned())
}

/// Lo que contesta el servidor en una sesión de stdio, paso a paso.
#[derive(Debug)]
struct Conversacion {
    saludo: Result<String, String>,
    listado: Result<Vec<Value>, String>,
    llamada: Result<String, String>,
    cierre: Result<String, String>,
}

impl Conversacion {
    /// Una sesión que no llegó a arrancar: cada paso del protocolo dice lo mismo.
    fn sin_sesion(fallo: String) -> Self {
        Self {
            saludo: Err(fallo.clone()),
            listado: Err(fallo.clone()),
            llamada: Err(fallo.clone()),
            cierre: Err(fallo),
        }
    }
}

/// Habla con el servidor una vez: saludar, listar, llamar y cerrar.
fn conversar(
    binario: &Path,
    protocolo: &str,
    caso: &Value,
    entorno: &[(String, String)],
    limite: Duration,
) -> Conversacion {
    let mut sesion = match Sesion::arrancar(binario, entorno) {
        Ok(sesion) => sesion,
        Err(fallo) => return Conversacion::sin_sesion(fallo),
    };
    let saludo = saludar(&mut sesion, protocolo, limite);
    let listado = match &saludo {
        Err(fallo) => Err(format!("sin saludo: {fallo}")),
        Ok(_) => listar(&mut sesion, limite),
    };
    let llamada = match &listado {
        Err(fallo) => Err(format!("sin listado: {fallo}")),
        Ok(_) => llamar(&mut sesion, caso, limite),
    };
    let cierre = cerrar(&mut sesion, limite);
    Conversacion {
        saludo,
        listado,
        llamada,
        cierre,
    }
}

fn saludar(sesion: &mut Sesion, protocolo: &str, limite: Duration) -> Result<String, String> {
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
    if saludo["result"]["protocolVersion"] != protocolo {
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
    Ok(format!(
        "protocolo {protocolo} negociado, se presenta como «{nombre}»"
    ))
}

fn listar(sesion: &mut Sesion, limite: Duration) -> Result<Vec<Value>, String> {
    let listado = sesion.peticion(
        &json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}}),
        limite,
    )?;
    listado["result"]["tools"]
        .as_array()
        .cloned()
        .ok_or_else(|| "tools/list no devolvió una lista".to_owned())
}

fn llamar(sesion: &mut Sesion, caso: &Value, limite: Duration) -> Result<String, String> {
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
    Ok(format!(
        "«{}» devuelve el texto del oráculo ({} caracteres)",
        caso["herramienta"].as_str().unwrap_or("?"),
        esperado.chars().count()
    ))
}

fn cerrar(sesion: &mut Sesion, limite: Duration) -> Result<String, String> {
    for linea in sesion.leidas() {
        if serde_json::from_str::<Value>(linea).is_err() {
            return Err(format!("stdout llevó una línea que no es JSON: {linea}"));
        }
    }
    let lineas = sesion.leidas().len();
    sesion.cerrar_entrada();
    let arranque = Instant::now();
    let estado = sesion.esperar(limite)?;
    if !estado.success() {
        return Err(format!("salió con {estado} al cerrarle la entrada"));
    }
    Ok(format!(
        "{lineas} líneas JSON-RPC y salida 0 al cerrar la entrada en {} ms",
        arranque.elapsed().as_millis()
    ))
}

/// Dónde está el dorado del oráculo si no se dice otra cosa.
#[must_use]
pub(crate) fn fixtures_por_defecto() -> PathBuf {
    carpeta_de_dorados().join("pilot_cases.json")
}

/// Dónde está el inventario del oráculo si no se dice otra cosa.
#[must_use]
pub(crate) fn inventario_por_defecto() -> PathBuf {
    carpeta_de_dorados().join("tools_manifest.json")
}

fn carpeta_de_dorados() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("fixtures")
        .join("golden")
}
