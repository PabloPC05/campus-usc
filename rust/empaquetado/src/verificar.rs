//! Verificar un artefacto desplegado: manifiesto, componentes, documentos de cliente, herramientas y
//! contrato stdio.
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

use crate::cliente;
use crate::destinos::{self, Destino};
use crate::hash::{hex, sha256};
use crate::inventario::Inventario;
use crate::manifiesto;
use crate::proceso::{self, Hijos};
use crate::stdio::Sesion;
use crate::unzip;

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
        self.comprobar_los_documentos_de_cliente();
        self.comprobar_el_manifiesto_de_fuera();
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
        }
    }

    /// Los tres documentos de cliente y el paquete `.mcpb`.
    ///
    /// Una vez por artefacto y no una por componente: hablan del artefacto entero, y el binario que
    /// el paquete tiene que llevar dentro es el del rol `mcp-cli`, que se busca aquí.
    fn comprobar_los_documentos_de_cliente(&mut self) {
        let comprobaciones = comprobar_cliente(&self.opciones.directorio, &self.documento);
        self.recolector.comprobaciones.extend(comprobaciones);
    }

    /// El `sha256_archivo` del manifiesto de fuera contra el archivo de verdad.
    ///
    /// Es la comprobación que podría dar verde sin comprobar nada si se callara, así que dice lo
    /// que ha podido mirar. Una carpeta descomprimida sin su archivo, o sin el manifiesto de fuera,
    /// se verifica igual: no falta nada de lo que viaja dentro. Lo que no se perdona es que los dos
    /// estén y el hash no cuadre.
    fn comprobar_el_manifiesto_de_fuera(&mut self) {
        let resultado = revisar_manifiesto_de_fuera(&self.opciones.directorio, &self.documento);
        self.recolector.anotar("manifiesto de fuera", resultado);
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

/// Las comprobaciones de los documentos de cliente y del paquete `.mcpb`.
///
/// Se llaman **una vez por artefacto**, no una por componente: los tres documentos y el paquete
/// hablan del artefacto entero, y el binario que el paquete tiene que llevar dentro es el del rol
/// `mcp-cli`. Se emiten siempre los cuatro nombres: si algo falta antes de empezar —un destino que
/// no se conoce, un componente que no está— los cuatro dicen por qué, que es más útil que un
/// informe con dos comprobaciones y dos silencios.
fn comprobar_cliente(directorio: &Path, documento: &Value) -> Vec<Comprobacion> {
    let mut recolector = Recolector::default();
    match contexto_de_cliente(documento) {
        Err(fallo) => {
            for nombre in nombres_del_cliente() {
                recolector.anotar(nombre, Err(fallo.clone()));
            }
        }
        Ok((destino, version, principal)) => {
            recolector.anotar(
                "cliente mcp.json",
                revisar_mcp(directorio, documento, destino),
            );
            recolector.anotar(
                "cliente plugin.json",
                revisar_plugin(directorio, documento, &version),
            );
            recolector.anotar(
                "cliente manifest.json",
                revisar_manifest_de_cliente(directorio, documento, destino, &version),
            );
            recolector.anotar(
                "paquete .mcpb",
                revisar_paquete(directorio, documento, destino, &version, &principal),
            );
        }
    }
    recolector.comprobaciones
}

/// Los nombres de las comprobaciones de cliente, en el orden en que se anotan.
fn nombres_del_cliente() -> [&'static str; 4] {
    [
        "cliente mcp.json",
        "cliente plugin.json",
        "cliente manifest.json",
        "paquete .mcpb",
    ]
}

/// El destino, la versión y el componente que habla MCP, que es el que el paquete tiene que llevar.
fn contexto_de_cliente(documento: &Value) -> Result<(Destino, String, Componente), String> {
    let destino_id = texto_de(documento, "destino")?;
    let destino = destinos::buscar(&destino_id)
        .ok_or_else(|| format!("«{destino_id}» no es un destino conocido"))?;
    let version = texto_de(documento, "version")?;
    let principal = componentes_declarados(documento)?
        .into_iter()
        .find(|componente| componente.rol == manifiesto::ROL_MCP)
        .ok_or_else(|| {
            format!(
                "el manifiesto no declara ningún componente con rol «{}»",
                manifiesto::ROL_MCP
            )
        })?;
    Ok((destino, version, principal))
}

/// La ruta de un documento de cliente, tal y como la declara el bloque `cliente` del manifiesto.
fn ruta_de_cliente(documento: &Value, clave: &str) -> Result<String, String> {
    documento["cliente"][clave]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("el manifiesto no trae «cliente.{clave}» como texto"))
}

/// Un documento de cliente: su ruta, lo que dice y su texto tal cual.
fn leer_documento_de_cliente(
    directorio: &Path,
    documento: &Value,
    clave: &str,
) -> Result<(String, Value, String), String> {
    let ruta = ruta_de_cliente(documento, clave)?;
    let completa = directorio.join(&ruta);
    let texto = std::fs::read_to_string(&completa)
        .map_err(|error| format!("no se pudo leer {}: {error}", completa.display()))?;
    let valor: Value = serde_json::from_str(&texto)
        .map_err(|error| format!("{ruta} no es JSON válido: {error}"))?;
    Ok((ruta, valor, texto))
}

/// `cliente/mcp.json`: un servidor, por stdio, apuntando al binario que está en el artefacto.
fn revisar_mcp(directorio: &Path, documento: &Value, destino: Destino) -> Result<String, String> {
    let (ruta, valor, texto) = leer_documento_de_cliente(directorio, documento, "mcp")?;
    if valor["$schema"] != cliente::ESQUEMA_MCP {
        return Err(format!(
            "{ruta} declara el esquema {} y se esperaba {}",
            valor["$schema"],
            cliente::ESQUEMA_MCP
        ));
    }
    // Ningún intérprete, en ninguna parte del documento: ni `python`, ni `python3`, ni un
    // `runtime/arranque.py` metido en `args`. Se mira el texto entero porque el comando no es el
    // único sitio donde podría aparecer.
    if texto.to_lowercase().contains("python") {
        return Err(format!(
            "{ruta} nombra «python»: el comando tiene que ser el binario del artefacto, sin \
             intérprete"
        ));
    }
    let servidores = valor["mcpServers"]
        .as_object()
        .ok_or_else(|| format!("{ruta} no trae «mcpServers» como objeto"))?;
    if servidores.len() != 1 {
        let nombres: Vec<&str> = servidores.keys().map(String::as_str).collect();
        return Err(format!(
            "{ruta} declara {} servidores ({}) y tiene que declarar uno solo, «{}»",
            servidores.len(),
            nombres.join(", "),
            cliente::NOMBRE_CLIENTE
        ));
    }
    let Some(servidor) = servidores.get(cliente::NOMBRE_CLIENTE) else {
        let nombres: Vec<&str> = servidores.keys().map(String::as_str).collect();
        return Err(format!(
            "{ruta} no declara un servidor «{}», sino {}",
            cliente::NOMBRE_CLIENTE,
            nombres.join(", ")
        ));
    };
    let archivo = destino.ruta_componente(destinos::NOMBRE_MCP);
    let esperado = cliente::comando_del_plugin(&archivo);
    if servidor["type"] != "stdio" {
        return Err(format!(
            "{ruta}: el tipo es {} y tiene que ser «stdio»",
            servidor["type"]
        ));
    }
    if servidor["command"] != esperado.as_str() {
        return Err(format!(
            "{ruta}: el comando es {} y tiene que ser «{esperado}»",
            servidor["command"]
        ));
    }
    match servidor["args"].as_array() {
        Some(args) if args.is_empty() => {}
        otro => {
            return Err(format!(
                "{ruta}: «args» tiene que ser una lista vacía y es {otro:?}"
            ));
        }
    }
    if servidor["cwd"] != cliente::VARIABLE_PLUGIN {
        return Err(format!(
            "{ruta}: «cwd» es {} y tiene que ser «{}»",
            servidor["cwd"],
            cliente::VARIABLE_PLUGIN
        ));
    }
    // El fichero al que apunta tiene que estar de verdad en el artefacto.
    if !directorio.join(&archivo).is_file() {
        return Err(format!(
            "{ruta} apunta a {archivo}, que no está en {}",
            directorio.display()
        ));
    }
    Ok(format!(
        "{ruta}: un servidor «{}» por stdio, «{esperado}» en «{}», sin intérprete",
        cliente::NOMBRE_CLIENTE,
        cliente::VARIABLE_PLUGIN
    ))
}

/// `cliente/plugin.json`: es el piloto, con su nombre y su versión, y solo lee.
fn revisar_plugin(directorio: &Path, documento: &Value, version: &str) -> Result<String, String> {
    let (ruta, valor, _) = leer_documento_de_cliente(directorio, documento, "plugin")?;
    if valor["name"] != cliente::NOMBRE_CLIENTE {
        return Err(format!(
            "{ruta} se llama {} y el artefacto es «{}»",
            valor["name"],
            cliente::NOMBRE_CLIENTE
        ));
    }
    if valor["version"] != version {
        return Err(format!(
            "{ruta} dice la versión {} y el artefacto es {version}",
            valor["version"]
        ));
    }
    let capacidades = valor["extensions"][cliente::EXTENSION_OPENAI]["interface"]["capabilities"]
        .as_array()
        .ok_or_else(|| {
            format!(
                "{ruta} no trae «extensions.{}.interface.capabilities» como lista",
                cliente::EXTENSION_OPENAI
            )
        })?;
    if capacidades.is_empty() {
        return Err(format!("{ruta} no declara ninguna capacidad"));
    }
    // Se recorre el documento entero: una capacidad de escritura declarada en otro sitio también
    // promete algo que este piloto no hace.
    let mut ajenas = Vec::new();
    recorrer(&valor, &mut |clave, valor| {
        if clave != "capabilities" {
            return;
        }
        if let Some(lista) = valor.as_array() {
            for capacidad in lista {
                if capacidad.as_str() != Some(cliente::CAPACIDAD_LECTURA) {
                    ajenas.push(capacidad.to_string());
                }
            }
        }
    });
    if !ajenas.is_empty() {
        return Err(format!(
            "{ruta} declara las capacidades {} y el piloto solo lee: la única que puede declarar \
             es «{}»",
            ajenas.join(", "),
            cliente::CAPACIDAD_LECTURA
        ));
    }
    // Si algún día declara un `onboardingSkill`, el fichero tiene que existir de verdad.
    let mut habilidades = Vec::new();
    recorrer(&valor, &mut |clave, valor| {
        if clave == "onboardingSkill"
            && let Some(skill) = valor.as_str()
        {
            habilidades.push(skill.to_owned());
        }
    });
    for skill in habilidades {
        let limpia = skill.trim_start_matches("./");
        if !directorio.join(limpia).is_file() {
            return Err(format!(
                "{ruta} declara «onboardingSkill: {skill}» y ese fichero no está en el artefacto"
            ));
        }
    }
    Ok(format!(
        "{ruta}: name «{}», versión {version}, capacidades solo «{}»",
        cliente::NOMBRE_CLIENTE,
        cliente::CAPACIDAD_LECTURA
    ))
}

/// `cliente/manifest.json`: las mismas reglas que el manifiesto que va en el `.mcpb`.
fn revisar_manifest_de_cliente(
    directorio: &Path,
    documento: &Value,
    destino: Destino,
    version: &str,
) -> Result<String, String> {
    let (ruta, valor, _) = leer_documento_de_cliente(directorio, documento, "manifest")?;
    // Un icono declarado tiene que existir en el paquete, y quien lo tiene es el `.mcpb`. Solo se
    // abre para esto: si no declara icono —hoy no lo declara— no hay nada que buscar dentro.
    let paquete = valor
        .get("icon")
        .filter(|icono| !icono.is_null())
        .and_then(|_| nombres_del_paquete(directorio, documento, destino, version));
    let detalle = revisar_manifest_mcpb(&valor, destino, version, paquete.as_deref())?;
    Ok(format!("{ruta}: {detalle}"))
}

/// Los nombres de las entradas del `.mcpb`, si el paquete se puede abrir.
///
/// No es una comprobación: es lo que hace falta para saber si un icono declarado está dentro. Que el
/// paquete falte o no se abra lo dice la comprobación «paquete .mcpb», no esta.
fn nombres_del_paquete(
    directorio: &Path,
    documento: &Value,
    destino: Destino,
    version: &str,
) -> Option<Vec<String>> {
    let nombre = ruta_de_cliente(documento, "mcpb")
        .unwrap_or_else(|_| cliente::nombre_mcpb(destino, version));
    let bytes = std::fs::read(buscar_al_lado(directorio, &nombre)?).ok()?;
    let entradas = unzip::leer(&bytes).ok()?;
    Some(entradas.into_iter().map(|entrada| entrada.nombre).collect())
}

/// Las reglas de un `manifest.json` de `.mcpb`, venga del artefacto o de dentro del paquete.
///
/// `paquete` son los nombres de las entradas del `.mcpb`, cuando se pueden leer: con ellos se
/// comprueba que un `icon` declarado existe de verdad. Sin lista, el icono solo se mira de forma, y
/// eso solo pasa cuando el paquete no está o no se pudo abrir, que ya es un fallo por su cuenta.
fn revisar_manifest_mcpb(
    documento: &Value,
    destino: Destino,
    version: &str,
    paquete: Option<&[String]>,
) -> Result<String, String> {
    if documento["manifest_version"] != cliente::MANIFEST_VERSION {
        return Err(format!(
            "manifest_version es {} y tiene que ser «{}»",
            documento["manifest_version"],
            cliente::MANIFEST_VERSION
        ));
    }
    if documento["$schema"] != cliente::ESQUEMA_MCPB {
        return Err(format!(
            "$schema es {} y tiene que ser el del esquema 0.4: {}",
            documento["$schema"],
            cliente::ESQUEMA_MCPB
        ));
    }
    let nombre = format!("{}-{}", destinos::NOMBRE_MCP, destino.id);
    if documento["name"] != nombre.as_str() {
        return Err(format!(
            "name es {} y tiene que ser «{nombre}»: un paquete es un destino",
            documento["name"]
        ));
    }
    if documento["version"] != version {
        return Err(format!(
            "version es {} y el artefacto es {version}",
            documento["version"]
        ));
    }
    if documento["server"]["type"] != "binary" {
        return Err(format!(
            "server.type es {} y tiene que ser «binary»: el paquete lleva un binario nativo",
            documento["server"]["type"]
        ));
    }
    let entrada = documento["server"]["entry_point"]
        .as_str()
        .ok_or_else(|| "no trae «server.entry_point» como texto".to_owned())?;
    if !ruta_dentro_del_paquete(entrada) {
        return Err(format!(
            "entry_point «{entrada}» se sale del paquete o no es una ruta relativa"
        ));
    }
    let esperado = cliente::comando_en_el_paquete(entrada);
    let comando = &documento["server"]["mcp_config"]["command"];
    if comando != esperado.as_str() {
        return Err(format!(
            "mcp_config.command es {comando} y tiene que ser «{esperado}»"
        ));
    }
    // Ni `${HOME}` ni rutas absolutas: el paquete tiene que poder abrirse donde lo dejen.
    let mut textos = Vec::new();
    textos_del_documento(documento, &mut textos);
    if let Some(malo) = textos.iter().find(|texto| texto.contains("${HOME}")) {
        return Err(format!(
            "«{malo}» usa ${{HOME}}: en mcp_config solo se sustituye ${{__dirname}}"
        ));
    }
    if let Some(malo) = textos.iter().find(|texto| ruta_absoluta(texto)) {
        return Err(format!(
            "«{malo}» es una ruta absoluta: el manifiesto tiene que ser relativo al paquete"
        ));
    }
    let plataformas = documento["compatibility"]["platforms"]
        .as_array()
        .ok_or_else(|| "no trae «compatibility.platforms» como lista".to_owned())?;
    if !plataformas
        .iter()
        .any(|plataforma| plataforma == destino.plataforma)
    {
        let nombres: Vec<String> = plataformas.iter().map(Value::to_string).collect();
        return Err(format!(
            "compatibility.platforms dice [{}] y el destino {} es «{}»",
            nombres.join(", "),
            destino.id,
            destino.plataforma
        ));
    }
    // Un icono declarado tiene que existir; hoy no hay ninguno en el repositorio y no se finge.
    if let Some(icono) = documento.get("icon").filter(|valor| !valor.is_null()) {
        let icono = icono
            .as_str()
            .ok_or_else(|| "«icon» no es una ruta de texto".to_owned())?;
        if icono.contains("${") || !ruta_dentro_del_paquete(icono) {
            return Err(format!(
                "icon «{icono}» tiene que ser una ruta relativa al paquete, sin variables"
            ));
        }
        if let Some(nombres) = paquete
            && !nombres.iter().any(|nombre| nombre == icono)
        {
            return Err(format!(
                "declara el icono «{icono}» y ese fichero no está en el paquete"
            ));
        }
    }
    Ok(format!(
        "manifest_version {}, server.type binary, entry_point {entrada}, plataforma {}",
        cliente::MANIFEST_VERSION,
        destino.plataforma
    ))
}

/// El paquete `.mcpb`: se abre, y lo que lleva dentro es lo que el artefacto declara.
///
/// Se abre, se mira su manifiesto y se compara su binario con el componente `mcp-cli`.
///
/// Son cuatro pasos encadenados —nombre, apertura, manifiesto y hash— y partirlos en funciones
/// dejaría cuatro firmas para el mismo informe; la longitud la paga el detalle de los mensajes.
#[allow(clippy::too_many_lines)]
fn revisar_paquete(
    directorio: &Path,
    documento: &Value,
    destino: Destino,
    version: &str,
    principal: &Componente,
) -> Result<String, String> {
    let nombre = ruta_de_cliente(documento, "mcpb")
        .unwrap_or_else(|_| cliente::nombre_mcpb(destino, version));
    if !ruta_dentro_del_paquete(&nombre) {
        return Err(format!(
            "«{nombre}» no es un nombre de fichero relativo: el .mcpb va al lado del artefacto"
        ));
    }
    let ruta = buscar_al_lado(directorio, &nombre).ok_or_else(|| {
        format!(
            "no se encontró el paquete «{nombre}»: se buscó al lado de la carpeta del artefacto y \
             en las carpetas hermanas de su padre. El .mcpb se escribe al lado del archivo"
        )
    })?;
    let bytes = std::fs::read(&ruta)
        .map_err(|error| format!("no se pudo leer el paquete {}: {error}", ruta.display()))?;
    let entradas = unzip::leer(&bytes)
        .map_err(|error| format!("{} no es un .mcpb legible: {error}", ruta.display()))?;
    if entradas.is_empty() {
        return Err(format!("{} no trae ninguna entrada", ruta.display()));
    }
    let basura: Vec<&str> = entradas
        .iter()
        .map(|entrada| entrada.nombre.as_str())
        .filter(|nombre| es_basura(nombre))
        .collect();
    if !basura.is_empty() {
        return Err(format!(
            "{} trae entradas que no deberían estar: {}",
            ruta.display(),
            basura.join(", ")
        ));
    }
    let nombres: Vec<String> = entradas
        .iter()
        .map(|entrada| entrada.nombre.clone())
        .collect();
    let Some(manifiesto) = entradas
        .iter()
        .find(|entrada| entrada.nombre == cliente::MANIFEST_EN_EL_PAQUETE)
    else {
        let anidados: Vec<&str> = nombres
            .iter()
            .map(String::as_str)
            .filter(|nombre| nombre.ends_with("manifest.json"))
            .collect();
        return Err(if anidados.is_empty() {
            format!(
                "{} no trae «{}»: sin manifiesto el cliente no sabe qué arrancar",
                ruta.display(),
                cliente::MANIFEST_EN_EL_PAQUETE
            )
        } else {
            format!(
                "{} trae el manifiesto dentro de una carpeta ({}): tiene que estar en la raíz, sin \
                 carpeta por delante",
                ruta.display(),
                anidados.join(", ")
            )
        });
    };
    let valor: Value = serde_json::from_slice(&manifiesto.contenido).map_err(|error| {
        format!(
            "el {} de {} no es JSON válido: {error}",
            cliente::MANIFEST_EN_EL_PAQUETE,
            ruta.display()
        )
    })?;
    revisar_manifest_mcpb(&valor, destino, version, Some(&nombres))?;
    let esperada = cliente::entrada_mcpb(destino);
    let Some(binario) = entradas.iter().find(|entrada| entrada.nombre == esperada) else {
        return Err(format!(
            "{} no trae «{esperada}»: el paquete lleva el binario del artefacto dentro",
            ruta.display()
        ));
    };
    if !binario.ejecutable() {
        return Err(format!(
            "«{esperada}» va con modo {:04o}: sin bit de ejecución el cliente no podría arrancarlo",
            binario.modo
        ));
    }
    let suma = hex(&sha256(&binario.contenido));
    if suma != principal.sha256 {
        return Err(format!(
            "«{esperada}» tiene sha256 {suma} y el componente {} declara {}",
            principal.archivo, principal.sha256
        ));
    }
    let sha256_paquete = hex(&sha256(&bytes));
    let (ruta_de_fuera, externo) = manifiesto_de_fuera(directorio, documento)?;
    let declarada = externo["sha256_mcpb"].as_str().ok_or_else(|| {
        format!(
            "{} no trae «sha256_mcpb»: sin él no hay contra qué comparar el paquete",
            ruta_de_fuera.display()
        )
    })?;
    if declarada != sha256_paquete {
        return Err(format!(
            "{} tiene sha256 {sha256_paquete} y {} declara {declarada}",
            ruta.display(),
            ruta_de_fuera.display()
        ));
    }
    Ok(format!(
        "{nombre}: {} entradas, «{}» en la raíz, «{esperada}» {:04o} con el sha256 del componente \
         y sha256 {sha256_paquete}, el que declara el manifiesto de fuera",
        entradas.len(),
        cliente::MANIFEST_EN_EL_PAQUETE,
        binario.modo
    ))
}

/// Cómo se llama el manifiesto que va al lado del archivo: el del artefacto con `.json`.
fn nombre_del_manifiesto_de_fuera(directorio: &Path, documento: &Value) -> String {
    match texto_de(documento, "archivo") {
        Ok(archivo) => Path::new(&archivo)
            .with_extension("json")
            .to_string_lossy()
            .into_owned(),
        Err(_) => directorio.file_name().map_or_else(
            || "artefacto.json".to_owned(),
            |nombre| format!("{}.json", nombre.to_string_lossy()),
        ),
    }
}

/// El `sha256_archivo` que el manifiesto de fuera declara, contra el archivo de verdad.
///
/// Tres desenlaces, y solo uno es un fallo: los dos ficheros están y el hash cuadra (se dice el
/// hash); falta el manifiesto de fuera, o falta el archivo (se dice cuál y no se falla, porque una
/// carpeta descomprimida sin sus ficheros de al lado es una forma válida de verificarla); o están
/// los dos y no cuadra (fallo, con los dos números).
fn revisar_manifiesto_de_fuera(directorio: &Path, documento: &Value) -> Result<String, String> {
    let nombre_externo = nombre_del_manifiesto_de_fuera(directorio, documento);
    let Some(ruta_externo) = buscar_al_lado(directorio, &nombre_externo) else {
        return Ok(format!(
            "no está {nombre_externo} al lado del artefacto: el sha256 del archivo no se puede \
             comparar, y una carpeta descomprimida sin él se verifica igual"
        ));
    };
    // Si está y no es JSON válido, eso sí es un fallo: alguien publicó un manifiesto roto.
    let externo = manifiesto::leer(&ruta_externo)?;
    let archivo = match texto_de(documento, "archivo") {
        Ok(archivo) => archivo,
        Err(fallo) => {
            return Ok(format!(
                "{} está, pero el manifiesto de dentro no dice qué archivo comparar: {fallo}",
                ruta_externo.display()
            ));
        }
    };
    let Some(ruta_archivo) = buscar_al_lado(directorio, &archivo) else {
        return Ok(format!(
            "{} está, pero no se encontró «{archivo}» al lado del artefacto: no hay archivo con el \
             que comparar su sha256_archivo",
            ruta_externo.display()
        ));
    };
    let declarada = externo["sha256_archivo"].as_str().ok_or_else(|| {
        format!(
            "{} no trae «sha256_archivo» como texto",
            ruta_externo.display()
        )
    })?;
    let real = manifiesto::hash_de(&ruta_archivo)?;
    if declarada != real {
        return Err(format!(
            "{} dice sha256_archivo {declarada} y {} es {real}",
            ruta_externo.display(),
            ruta_archivo.display()
        ));
    }
    Ok(format!(
        "{archivo}: sha256_archivo {real}, el mismo que el del fichero"
    ))
}

/// El manifiesto que va al lado del archivo: el único que puede declarar el hash del `.mcpb`.
fn manifiesto_de_fuera(directorio: &Path, documento: &Value) -> Result<(PathBuf, Value), String> {
    let nombre = nombre_del_manifiesto_de_fuera(directorio, documento);
    let ruta = buscar_al_lado(directorio, &nombre).ok_or_else(|| {
        format!(
            "no se encontró {nombre} al lado del artefacto: sin el manifiesto de fuera no hay contra \
             qué comparar el sha256 del .mcpb"
        )
    })?;
    let valor = manifiesto::leer(&ruta)?;
    Ok((ruta, valor))
}

/// Dónde está un fichero que va **al lado** del archivo, no dentro de la carpeta del artefacto.
///
/// El primer sitio es el que deja `empaquetar`: junto a la carpeta desplegada. El segundo cubre a
/// quien descomprime el archivo en otro directorio —CI lo hace en `target/extraido` y deja el
/// `.tar` con sus ficheros de al lado en `target/artefactos`—: la carpeta descomprimida y la que
/// tiene los ficheros de al lado son hermanas, así que se mira un nivel más arriba. La búsqueda es
/// de un solo nivel, por nombre exacto y en orden alfabético: no hay forma de que devuelva el
/// fichero de otro artefacto ni de que dos ejecuciones elijan uno distinto.
fn buscar_al_lado(directorio: &Path, nombre: &str) -> Option<PathBuf> {
    let padre = directorio.parent().unwrap_or_else(|| Path::new("."));
    let al_lado = padre.join(nombre);
    if al_lado.is_file() {
        return Some(al_lado);
    }
    let mut hermanas: Vec<PathBuf> = std::fs::read_dir(padre.parent()?)
        .ok()?
        .filter_map(std::result::Result::ok)
        .map(|entrada| entrada.path().join(nombre))
        .filter(|ruta| ruta.is_file())
        .collect();
    hermanas.sort();
    hermanas.into_iter().next()
}

/// Si un nombre es una ruta relativa que no se sale del paquete.
fn ruta_dentro_del_paquete(nombre: &str) -> bool {
    !nombre.is_empty()
        && !nombre.starts_with('/')
        && !nombre.contains('\\')
        && !nombre.contains(':')
        && !nombre
            .split('/')
            .any(|tramo| tramo.is_empty() || tramo == ".." || tramo == ".")
}

/// Si un texto es una ruta absoluta de las que no pueden viajar en un manifiesto.
fn ruta_absoluta(texto: &str) -> bool {
    texto.starts_with('/')
        || texto.starts_with("file://")
        || texto.get(1..2) == Some(":")
        || texto.contains(":\\")
}

/// Todos los textos de un documento JSON, en cualquier nivel.
fn textos_del_documento(valor: &Value, salida: &mut Vec<String>) {
    match valor {
        Value::String(texto) => salida.push(texto.clone()),
        Value::Array(lista) => {
            for valor in lista {
                textos_del_documento(valor, salida);
            }
        }
        Value::Object(mapa) => {
            for valor in mapa.values() {
                textos_del_documento(valor, salida);
            }
        }
        _ => {}
    }
}

/// Recorre un documento JSON y llama a `visitar` con cada par clave/valor, en cualquier nivel.
fn recorrer(valor: &Value, visitar: &mut impl FnMut(&str, &Value)) {
    match valor {
        Value::Object(mapa) => {
            for (clave, valor) in mapa {
                visitar(clave, valor);
                recorrer(valor, visitar);
            }
        }
        Value::Array(lista) => {
            for valor in lista {
                recorrer(valor, visitar);
            }
        }
        _ => {}
    }
}

/// Las entradas que un paquete de cliente no debería llevar nunca.
///
/// El nombre ya viene en minúsculas de la línea de arriba, así que comparar con `.pyc` y `.ds_store`
/// **es** una comparación sin mayúsculas: el aviso de clippy mira el literal y no ve el
/// `to_lowercase`.
#[allow(clippy::case_sensitive_file_extension_comparisons)]
fn es_basura(nombre: &str) -> bool {
    let minusculas = nombre.to_lowercase();
    if minusculas.contains("__pycache__")
        || minusculas.ends_with(".pyc")
        || minusculas.ends_with(".ds_store")
    {
        return true;
    }
    minusculas
        .split('/')
        .any(|tramo| tramo == ".git" || tramo == "node_modules")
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
    // El dorado guarda el cable tal cual lo manda el oráculo: un bloque por elemento en las listas
    // (`bloques`) y el `structuredContent` cuando lo hay. `texto` es el formato anterior de un solo
    // bloque y se acepta como respaldo para dorados viejos.
    let esperados: Vec<String> = match caso["bloques"].as_array() {
        Some(bloques) => bloques
            .iter()
            .map(|bloque| {
                bloque
                    .as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| format!("el dorado trae un bloque que no es texto: {bloque}"))
            })
            .collect::<Result<_, _>>()?,
        None => vec![
            caso["texto"]
                .as_str()
                .ok_or_else(|| "el dorado no trae ni «bloques» ni «texto» del caso".to_owned())?
                .to_owned(),
        ],
    };
    let devueltos: Vec<String> = llamada["result"]["content"]
        .as_array()
        .ok_or_else(|| "la llamada no trae bloques de contenido".to_owned())?
        .iter()
        .map(|bloque| {
            bloque["text"]
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| format!("la llamada trae un bloque que no es texto: {bloque}"))
        })
        .collect::<Result<_, _>>()?;
    if devueltos != esperados {
        return Err(format!(
            "los bloques no son los del oráculo:\n  Rust:    {devueltos:?}\n  oráculo: {esperados:?}"
        ));
    }
    if let Some(estructurado) = caso.get("estructurado").filter(|valor| !valor.is_null()) {
        let devuelto = &llamada["result"]["structuredContent"];
        if devuelto != estructurado {
            return Err(format!(
                "el structuredContent no es el del oráculo:\n  Rust:    {devuelto}\n  oráculo: {estructurado}"
            ));
        }
    }
    let caracteres: usize = esperados.iter().map(|bloque| bloque.chars().count()).sum();
    Ok(format!(
        "«{}» devuelve {} bloque(s) y el texto del oráculo ({caracteres} caracteres)",
        caso["herramienta"].as_str().unwrap_or("?"),
        esperados.len()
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

/// El fichero del dorado del oráculo: el caso de referencia y su texto.
pub(crate) const FICHERO_DORADO: &str = "pilot_cases.json";

/// El fichero del inventario del oráculo: las herramientas que existen.
pub(crate) const FICHERO_INVENTARIO: &str = "tools_manifest.json";

/// Dónde está el dorado del oráculo si no se dice otra cosa.
///
/// # Errors
///
/// Si no está en ninguno de los sitios donde puede estar; el mensaje los enumera, porque un «no se
/// encontró» sin las rutas probadas no se puede arreglar.
pub(crate) fn fixtures_por_defecto() -> Result<PathBuf, String> {
    buscar_en_el_oraculo(FICHERO_DORADO, "--fixtures")
}

/// Dónde está el inventario del oráculo si no se dice otra cosa.
///
/// # Errors
///
/// Igual que el dorado: si no está, se dice en qué rutas se buscó.
pub(crate) fn inventario_por_defecto() -> Result<PathBuf, String> {
    buscar_en_el_oraculo(FICHERO_INVENTARIO, "--inventario")
}

/// Los sitios donde se busca un fichero del oráculo, en el orden en que se prueban.
///
/// El árbol de compilación no es el único sitio: un `campus-dist` copiado a otra carpeta sigue
/// teniendo que encontrar sus dorados, y un script que llama desde la raíz del repositorio no está
/// en la carpeta del crate. De ahí el orden: lo que hay al lado de quien llama, lo que hay al lado
/// del ejecutable, y solo al final la ruta del árbol donde se compiló, que en un binario copiado no
/// existe.
fn sitios_del_oraculo(fichero: &str) -> Vec<PathBuf> {
    let mut sitios = vec![
        // (a) y (b): desde el directorio actual. Un script en la raíz del repositorio usa el
        // segundo; uno que ya está en `rust/`, el primero.
        PathBuf::from("fixtures").join("golden").join(fichero),
        PathBuf::from("rust")
            .join("fixtures")
            .join("golden")
            .join(fichero),
    ];
    // (c) junto al ejecutable, que es lo único que viaja con el binario cuando se copia: en
    // `fixtures/golden/` al lado y en `../fixtures/golden/`, por si el binario va en un `bin/`.
    if let Ok(ejecutable) = std::env::current_exe()
        && let Some(carpeta) = ejecutable.parent()
    {
        sitios.push(carpeta.join("fixtures").join("golden").join(fichero));
        if let Some(padre) = carpeta.parent() {
            sitios.push(padre.join("fixtures").join("golden").join(fichero));
        }
    }
    // (d) el árbol donde se compiló, como hasta ahora.
    sitios.push(carpeta_de_dorados().join(fichero));
    sitios
}

/// El primer sitio de la lista que existe de verdad.
fn primera_que_existe(sitios: &[PathBuf]) -> Option<PathBuf> {
    sitios.iter().find(|ruta| ruta.is_file()).cloned()
}

/// El primer sitio donde está el fichero, o el error que enumera todos los que se probaron.
fn buscar_en_el_oraculo(fichero: &str, opcion: &str) -> Result<PathBuf, String> {
    let sitios = sitios_del_oraculo(fichero);
    primera_que_existe(&sitios).ok_or_else(|| error_de_no_encontrado(fichero, opcion, &sitios))
}

/// El error de un fichero del oráculo que no está en ninguno de los sitios probados.
fn error_de_no_encontrado(fichero: &str, opcion: &str, sitios: &[PathBuf]) -> String {
    let probadas: Vec<String> = sitios
        .iter()
        .map(|ruta| ruta.display().to_string())
        .collect();
    format!(
        "no se encontró «{fichero}»: se buscó en {}. Indícalo con {opcion} o ejecuta desde la raíz \
         del repositorio",
        probadas.join(", ")
    )
}

/// La carpeta de los dorados en el árbol donde se compiló: el último recurso.
fn carpeta_de_dorados() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("fixtures")
        .join("golden")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn los_sitios_van_del_directorio_actual_al_arbol_de_compilacion() {
        let sitios = sitios_del_oraculo(FICHERO_DORADO);
        assert_eq!(sitios[0], PathBuf::from("fixtures/golden/pilot_cases.json"));
        assert_eq!(
            sitios[1],
            PathBuf::from("rust/fixtures/golden/pilot_cases.json")
        );
        assert_eq!(
            sitios.last().map(PathBuf::as_path),
            Some(carpeta_de_dorados().join(FICHERO_DORADO).as_path()),
            "la ruta del árbol compilado va la última: en un binario copiado no existe"
        );
        // Los dos de junto al ejecutable van en medio, y son los dos: al lado y un nivel arriba.
        match std::env::current_exe() {
            Ok(ejecutable) => {
                let carpeta = ejecutable.parent().expect("la carpeta del ejecutable");
                assert_eq!(
                    sitios[2],
                    carpeta.join("fixtures").join("golden").join(FICHERO_DORADO)
                );
                assert_eq!(
                    sitios[3],
                    carpeta
                        .parent()
                        .expect("la carpeta de encima")
                        .join("fixtures")
                        .join("golden")
                        .join(FICHERO_DORADO)
                );
                assert_eq!(sitios.len(), 5, "{sitios:?}");
            }
            Err(_) => assert_eq!(sitios.len(), 3, "{sitios:?}"),
        }
    }

    #[test]
    fn se_queda_con_el_primero_que_existe() {
        let trabajo = std::env::temp_dir().join(format!("campus-oraculo-{}", std::process::id()));
        std::fs::create_dir_all(&trabajo).expect("carpeta temporal");
        let primero = trabajo.join("primero.json");
        let segundo = trabajo.join("segundo.json");
        std::fs::write(&segundo, b"{}").expect("escribir el segundo");
        let sitios = [primero.clone(), segundo.clone()];
        assert_eq!(primera_que_existe(&sitios), Some(segundo.clone()));
        std::fs::write(&primero, b"{}").expect("escribir el primero");
        assert_eq!(
            primera_que_existe(&sitios),
            Some(primero.clone()),
            "manda el orden: el primero que existe, no el último"
        );
        assert_eq!(primera_que_existe(&[trabajo.join("tercero.json")]), None);
        std::fs::remove_dir_all(&trabajo).ok();
    }

    // Un «no se encontró» sin las rutas probadas no se puede arreglar: el error las enumera todas.
    #[test]
    fn el_error_enumera_todas_las_rutas_probadas() {
        let sitios = [
            PathBuf::from("/no/existe/fixtures/golden/pilot_cases.json"),
            PathBuf::from("/tampoco/rust/fixtures/golden/pilot_cases.json"),
        ];
        let error = error_de_no_encontrado(FICHERO_DORADO, "--fixtures", &sitios);
        for ruta in &sitios {
            assert!(
                error.contains(&ruta.display().to_string()),
                "el error no nombra {ruta:?}: {error}"
            );
        }
        assert!(error.contains("--fixtures"), "{error}");
        assert!(error.contains(FICHERO_DORADO), "{error}");
    }

    // En este árbol los dorados están en `rust/fixtures/golden`: los valores por defecto tienen que
    // encontrarlos sin que nadie pase `--fixtures` ni `--inventario`.
    #[test]
    fn en_este_arbol_los_dorados_por_defecto_estan() {
        for resultado in [fixtures_por_defecto(), inventario_por_defecto()] {
            let ruta = resultado.expect("los dorados tienen que estar");
            assert!(ruta.is_file(), "{} no es un fichero", ruta.display());
        }
        assert!(
            fixtures_por_defecto()
                .expect("dorado")
                .ends_with(FICHERO_DORADO)
        );
        assert!(
            inventario_por_defecto()
                .expect("inventario")
                .ends_with(FICHERO_INVENTARIO)
        );
    }
}
