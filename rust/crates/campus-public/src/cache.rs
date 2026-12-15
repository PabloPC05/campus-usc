//! La política de la caché pública: TTL, tamaño, `stale-if-error` y validadores.
//!
//! Port de `campus_usc_core.public_http_cache.PublicHttpCache`, sin `asyncio` y sin reloj
//! propio: el tiempo entra como parámetro, así que la prueba es determinista. Lo que se
//! conserva sin cambios es la **política**, que es lo que de verdad importa:
//!
//! - se descarga y se **valida** antes de guardar: una respuesta con esquema nuevo no puede
//!   envenenar una entrada que ya servía;
//! - `no-store` se respeta siempre; `private` no, porque esta caché es de un solo cliente;
//! - un `Vary` que nombre `Accept` o `X-Requested-With` no se guarda, porque esta caché se
//!   indexa solo por URL;
//! - una copia caducada solo se sirve ante un fallo transitorio, y siempre marcada
//!   `degradada`;
//! - los documentos de referencia (planes, catálogo) viven más que una página cualquiera.
//!
//! El oráculo usa `time.monotonic` y `datetime.now(UTC)`; aquí el llamante pasa un reloj
//! monótono en segundos y la marca de pared en ISO 8601.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

/// TTL por defecto de una página pública: cinco minutos.
pub const TTL_POR_DEFECTO: f64 = 300.0;
/// Cuánto puede sobrevivir una copia caducada si la red falla.
pub const OBSOLETA_SI_ERROR_POR_DEFECTO: f64 = 3_600.0;
/// Entradas por defecto.
pub const MAX_ENTRADAS_POR_DEFECTO: usize = 128;
/// Bytes totales por defecto.
pub const MAX_BYTES_POR_DEFECTO: usize = 64_000_000;
/// TTL de los documentos de referencia: planes de estudio y catálogo.
pub const TTL_REFERENCIA_POR_DEFECTO: f64 = 21_600.0;

/// Cabeceras de petición cuyo valor cambia según quién llama: una caché indexada por URL no
/// puede guardar una respuesta que dependa de ellas.
const CABECERAS_DEL_LLAMANTE: [&str; 2] = ["accept", "x-requested-with"];

/// Lo que se puede configurar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Opciones {
    /// Vida de una entrada normal, en segundos. `0` desactiva la caché.
    pub ttl_segundos: f64,
    /// Cuánto puede servirse una copia caducada ante un fallo, en segundos.
    pub obsoleta_si_error_segundos: f64,
    /// Entradas como mucho.
    pub max_entradas: usize,
    /// Bytes totales como mucho.
    pub max_bytes: usize,
    /// Vida de un documento de referencia (planes, catálogo).
    pub ttl_referencia_segundos: f64,
}

impl Default for Opciones {
    fn default() -> Self {
        Self {
            ttl_segundos: TTL_POR_DEFECTO,
            obsoleta_si_error_segundos: OBSOLETA_SI_ERROR_POR_DEFECTO,
            max_entradas: MAX_ENTRADAS_POR_DEFECTO,
            max_bytes: MAX_BYTES_POR_DEFECTO,
            ttl_referencia_segundos: TTL_REFERENCIA_POR_DEFECTO,
        }
    }
}

/// Una configuración que el oráculo rechaza, con su mismo texto.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheError(String);

impl CacheError {
    /// Un error con un mensaje para leer.
    #[must_use]
    pub fn nuevo(mensaje: impl Into<String>) -> Self {
        Self(mensaje.into())
    }

    /// El mensaje, sin adornos.
    #[must_use]
    pub fn mensaje(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for CacheError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for CacheError {}

/// De dónde salió lo que se devuelve.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Estado {
    /// Recién descargada o todavía dentro de su TTL.
    Fresca,
    /// El servidor contestó 304 y la copia sigue valiendo.
    Revalidada,
    /// Caducada y servida porque la red falló.
    Degradada,
}

impl Estado {
    /// El nombre que usa el oráculo en el JSON.
    #[must_use]
    pub fn nombre(self) -> &'static str {
        match self {
            Self::Fresca => "fresh",
            Self::Revalidada => "revalidated",
            Self::Degradada => "degraded",
        }
    }
}

/// La prueba de frescura que viaja con cada documento público.
#[derive(Debug, Clone, PartialEq)]
pub struct Metadatos {
    /// De dónde salió.
    pub estado: Estado,
    /// La URL que se pidió.
    pub url_pedida: String,
    /// La URL de la que se leyó, tras redirecciones.
    pub url_final: String,
    /// Si salió de la caché.
    pub exito_cache: bool,
    /// Cuándo se obtuvo, en ISO 8601.
    pub obtenida_en: String,
    /// Cuándo se validó por última vez, en ISO 8601.
    pub validada_en: String,
    /// Edad de la copia, en segundos.
    pub edad_segundos: f64,
    /// Vida útil que se le aplicó.
    pub ttl_segundos: f64,
    /// El tipo de medio, sin parámetros.
    pub tipo_medio: String,
    /// El `ETag`, si lo hubo y era seguro.
    pub etag: Option<String>,
    /// El `Last-Modified`, si lo hubo y era seguro.
    pub ultima_modificacion: Option<String>,
    /// Por qué se sirvió una copia degradada.
    pub motivo_degradado: Option<String>,
}

impl Metadatos {
    /// El resumen de un recurso, con los ocho campos que publica el oráculo.
    #[must_use]
    pub fn resumen_json(&self) -> Value {
        json!({
            "status": self.estado.nombre(),
            "hit": self.exito_cache,
            "fetched_at": self.obtenida_en,
            "validated_at": self.validada_en,
            "age_seconds": redondear(self.edad_segundos, 3),
            "ttl_seconds": self.ttl_segundos,
            "final_url": self.url_final,
            "degraded_reason": self.motivo_degradado,
        })
    }

    /// Los metadatos como el JSON del oráculo.
    #[must_use]
    pub fn a_json(&self) -> Value {
        json!({
            "status": self.estado.nombre(),
            "requested_url": self.url_pedida,
            "final_url": self.url_final,
            "cache_hit": self.exito_cache,
            "fetched_at": self.obtenida_en,
            "validated_at": self.validada_en,
            "age_seconds": self.edad_segundos,
            "ttl_seconds": self.ttl_segundos,
            "media_type": self.tipo_medio,
            "etag": self.etag,
            "last_modified": self.ultima_modificacion,
            "degraded_reason": self.motivo_degradado,
        })
    }
}

/// Un documento con su prueba de frescura.
#[derive(Debug, Clone, PartialEq)]
pub struct Respuesta {
    /// Los bytes del documento.
    pub contenido: Vec<u8>,
    /// La prueba de frescura.
    pub metadatos: Metadatos,
    /// La clave con la que se guarda (la URL pedida).
    pub clave: String,
    /// Si se puede guardar una vez validado.
    pub guardable: bool,
    /// Si viene de una descarga y aún puede guardarse.
    pub es_candidata: bool,
    /// Si puede servir de respaldo cuando la red falle.
    pub permite_obsoleta: bool,
}

impl Respuesta {
    /// Los metadatos como el JSON del oráculo.
    #[must_use]
    pub fn a_json(&self) -> Value {
        self.metadatos.a_json()
    }
}

#[derive(Debug, Clone)]
struct Entrada {
    contenido: Vec<u8>,
    url_final: String,
    obtenida_en_pared: String,
    validada_en_mono: f64,
    validada_en_pared: String,
    ttl_segundos: f64,
    permite_obsoleta: bool,
    tipo_medio: String,
    etag: Option<String>,
    ultima_modificacion: Option<String>,
}

/// Una caché en memoria con tope de entradas, de bytes y de tiempo.
#[derive(Debug, Clone)]
pub struct CachePublica {
    opciones: Opciones,
    entradas: Vec<(String, Entrada)>,
    bytes_totales: usize,
}

impl CachePublica {
    /// Una caché con la configuración del oráculo comprobada.
    ///
    /// # Errors
    ///
    /// [`CacheError`] con el texto del oráculo si algún valor se sale de su rango.
    pub fn nueva(opciones: Opciones) -> Result<Self, CacheError> {
        if !(0.0..=86_400.0).contains(&opciones.ttl_segundos) || opciones.ttl_segundos.is_nan() {
            return Err(CacheError::nuevo("ttl_seconds debe estar entre 0 y 86400"));
        }
        if !(0.0..=604_800.0).contains(&opciones.obsoleta_si_error_segundos)
            || opciones.obsoleta_si_error_segundos.is_nan()
        {
            return Err(CacheError::nuevo(
                "stale_if_error_seconds debe estar entre 0 y 604800",
            ));
        }
        if !(1..=4_096).contains(&opciones.max_entradas) {
            return Err(CacheError::nuevo("max_entries debe estar entre 1 y 4096"));
        }
        if !(1..=512_000_000).contains(&opciones.max_bytes) {
            return Err(CacheError::nuevo(
                "max_total_bytes debe estar entre 1 y 512000000",
            ));
        }
        if !(0.0..=604_800.0).contains(&opciones.ttl_referencia_segundos)
            || opciones.ttl_referencia_segundos.is_nan()
        {
            return Err(CacheError::nuevo(
                "reference_ttl_seconds debe estar entre 0 y 604800",
            ));
        }
        Ok(Self {
            opciones,
            entradas: Vec::new(),
            bytes_totales: 0,
        })
    }

    /// Cuántas entradas hay.
    #[must_use]
    pub fn cuantas_entradas(&self) -> usize {
        self.entradas.len()
    }

    /// Cuántos bytes guardados hay.
    #[must_use]
    pub fn bytes_totales(&self) -> usize {
        self.bytes_totales
    }

    /// La configuración en uso.
    #[must_use]
    pub fn opciones(&self) -> Opciones {
        self.opciones
    }

    fn indice(&mut self, clave: &str) -> Option<usize> {
        let posicion = self
            .entradas
            .iter()
            .position(|(guardada, _)| guardada == clave)?;
        // Tocar una entrada la mueve al final: el orden de `entradas` es el de uso.
        let entrada = self.entradas.remove(posicion);
        self.entradas.push(entrada);
        Some(self.entradas.len() - 1)
    }

    fn metadatos_de(
        clave: &str,
        entrada: &Entrada,
        estado: Estado,
        exito_cache: bool,
        motivo: Option<&str>,
        ahora: f64,
    ) -> Metadatos {
        Metadatos {
            estado,
            url_pedida: clave.to_owned(),
            url_final: entrada.url_final.clone(),
            exito_cache,
            obtenida_en: entrada.obtenida_en_pared.clone(),
            validada_en: entrada.validada_en_pared.clone(),
            edad_segundos: (ahora - entrada.validada_en_mono).max(0.0),
            ttl_segundos: entrada.ttl_segundos,
            tipo_medio: entrada.tipo_medio.clone(),
            etag: entrada.etag.clone(),
            ultima_modificacion: entrada.ultima_modificacion.clone(),
            motivo_degradado: motivo.map(str::to_owned),
        }
    }

    /// La copia, si todavía está dentro de su TTL.
    pub fn fresca(&mut self, clave: &str, ahora: f64) -> Option<Respuesta> {
        let posicion = self.indice(clave)?;
        let (clave_guardada, entrada) = &self.entradas[posicion];
        if ahora - entrada.validada_en_mono >= entrada.ttl_segundos {
            return None;
        }
        Some(Respuesta {
            contenido: entrada.contenido.clone(),
            metadatos: Self::metadatos_de(clave, entrada, Estado::Fresca, true, None, ahora),
            clave: clave_guardada.clone(),
            guardable: false,
            es_candidata: false,
            permite_obsoleta: entrada.permite_obsoleta,
        })
    }

    /// La copia guardada, esté o no caducada.
    pub fn obsoleta(&mut self, clave: &str, ahora: f64) -> Option<Respuesta> {
        let posicion = self.indice(clave)?;
        let (clave_guardada, entrada) = &self.entradas[posicion];
        Some(Respuesta {
            contenido: entrada.contenido.clone(),
            metadatos: Self::metadatos_de(clave, entrada, Estado::Fresca, true, None, ahora),
            clave: clave_guardada.clone(),
            guardable: false,
            es_candidata: false,
            permite_obsoleta: entrada.permite_obsoleta,
        })
    }

    /// Las cabeceras condicionales para pedir la misma URL sin volver a bajarla.
    pub fn condicionales(&mut self, clave: &str) -> BTreeMap<String, String> {
        let mut cabeceras = BTreeMap::new();
        let Some(posicion) = self.indice(clave) else {
            return cabeceras;
        };
        let (_, entrada) = &self.entradas[posicion];
        if let Some(etag) = &entrada.etag {
            cabeceras.insert(String::from("If-None-Match"), etag.clone());
        }
        if let Some(ultima) = &entrada.ultima_modificacion {
            cabeceras.insert(String::from("If-Modified-Since"), ultima.clone());
        }
        cabeceras
    }

    fn ttl(&self, referencia: bool) -> f64 {
        if self.opciones.ttl_segundos == 0.0 {
            return 0.0;
        }
        if referencia {
            self.opciones.ttl_referencia_segundos
        } else {
            self.opciones.ttl_segundos
        }
    }

    /// El servidor contestó 304: la copia sigue valiendo y se toca su fecha de validación.
    ///
    /// # Errors
    ///
    /// [`CacheError`] si no hay entrada que revalidar, como en el oráculo.
    pub fn revalidada(
        &mut self,
        clave: &str,
        cabeceras: Option<&BTreeMap<String, String>>,
        referencia: bool,
        ahora_pared: &str,
        ahora: f64,
    ) -> Result<Respuesta, CacheError> {
        let Some(posicion) = self.indice(clave) else {
            return Err(CacheError::nuevo(
                "La fuente devolvió 304 sin una entrada de caché",
            ));
        };
        let mut entrada = self.entradas[posicion].1.clone();
        if cabeceras.is_some_and(|mapa| mapa.contains_key("cache-control")) {
            let (_, vida, permite) =
                politica_de_cache(cabeceras.unwrap_or(&BTreeMap::new()), self.ttl(referencia));
            entrada.ttl_segundos = vida;
            entrada.permite_obsoleta = permite;
        }
        ahora_pared.clone_into(&mut entrada.validada_en_pared);
        entrada.validada_en_mono = ahora;
        if let Some(mapa) = cabeceras {
            if let Some(etag) = validador_seguro(mapa.get("etag").map(String::as_str)) {
                entrada.etag = Some(etag);
            }
            if let Some(ultima) = validador_seguro(mapa.get("last-modified").map(String::as_str)) {
                entrada.ultima_modificacion = Some(ultima);
            }
        }
        let metadatos = Self::metadatos_de(clave, &entrada, Estado::Revalidada, true, None, ahora);
        let contenido = entrada.contenido.clone();
        let permite_obsoleta = entrada.permite_obsoleta;
        self.entradas[posicion].1 = entrada;
        if cabeceras.is_some_and(|mapa| !cache_permitida(mapa)) {
            let (_, gastada) = self.entradas.remove(posicion);
            self.bytes_totales -= gastada.contenido.len();
        }
        Ok(Respuesta {
            contenido,
            metadatos,
            clave: clave.to_owned(),
            guardable: false,
            es_candidata: false,
            permite_obsoleta,
        })
    }

    /// Una copia caducada, solo si la política deja servirla y no ha pasado el margen.
    pub fn degradada(&mut self, clave: &str, motivo: &str, ahora: f64) -> Option<Respuesta> {
        let posicion = self.indice(clave)?;
        let (clave_guardada, entrada) = &self.entradas[posicion];
        let antiguedad = ahora - entrada.validada_en_mono - entrada.ttl_segundos;
        if !entrada.permite_obsoleta || antiguedad > self.opciones.obsoleta_si_error_segundos {
            return None;
        }
        Some(Respuesta {
            contenido: entrada.contenido.clone(),
            metadatos: Self::metadatos_de(
                clave,
                entrada,
                Estado::Degradada,
                true,
                Some(motivo),
                ahora,
            ),
            clave: clave_guardada.clone(),
            guardable: false,
            es_candidata: false,
            permite_obsoleta: entrada.permite_obsoleta,
        })
    }

    /// Una respuesta recién descargada, todavía sin guardar: hay que validarla y llamar a
    /// [`CachePublica::comprometer`].
    #[must_use]
    pub fn candidata(
        &self,
        clave: &str,
        url_final: &str,
        contenido: Vec<u8>,
        cabeceras: &BTreeMap<String, String>,
        referencia: bool,
        ahora_pared: &str,
    ) -> Respuesta {
        let (guardable, vida, permite_obsoleta) =
            politica_de_cache(cabeceras, self.ttl(referencia));
        let tipo_medio = cabeceras
            .get("content-type")
            .map(|valor| valor.split(';').next().unwrap_or_default().trim())
            .unwrap_or_default()
            .to_lowercase();
        let metadatos = Metadatos {
            estado: Estado::Fresca,
            url_pedida: clave.to_owned(),
            url_final: url_final.to_owned(),
            exito_cache: false,
            obtenida_en: ahora_pared.to_owned(),
            validada_en: ahora_pared.to_owned(),
            edad_segundos: 0.0,
            ttl_segundos: vida,
            tipo_medio,
            etag: validador_seguro(cabeceras.get("etag").map(String::as_str)),
            ultima_modificacion: validador_seguro(
                cabeceras.get("last-modified").map(String::as_str),
            ),
            motivo_degradado: None,
        };
        Respuesta {
            guardable: guardable && contenido.len() <= self.opciones.max_bytes,
            contenido,
            metadatos,
            clave: clave.to_owned(),
            es_candidata: true,
            permite_obsoleta,
        }
    }

    /// Guarda una respuesta **después** de que el llamante haya validado su esquema.
    pub fn comprometer(&mut self, respuesta: &Respuesta, ahora: f64) {
        if !respuesta.es_candidata {
            return;
        }
        let clave = respuesta.clave.clone();
        if let Some(posicion) = self
            .entradas
            .iter()
            .position(|(guardada, _)| *guardada == clave)
        {
            let (_, previa) = self.entradas.remove(posicion);
            self.bytes_totales -= previa.contenido.len();
        }
        if !respuesta.guardable {
            return;
        }
        let entrada = Entrada {
            contenido: respuesta.contenido.clone(),
            url_final: respuesta.metadatos.url_final.clone(),
            obtenida_en_pared: respuesta.metadatos.obtenida_en.clone(),
            validada_en_mono: ahora,
            validada_en_pared: respuesta.metadatos.validada_en.clone(),
            ttl_segundos: respuesta.metadatos.ttl_segundos,
            permite_obsoleta: respuesta.permite_obsoleta,
            tipo_medio: respuesta.metadatos.tipo_medio.clone(),
            etag: respuesta.metadatos.etag.clone(),
            ultima_modificacion: respuesta.metadatos.ultima_modificacion.clone(),
        };
        self.bytes_totales += entrada.contenido.len();
        self.entradas.push((clave, entrada));
        while self.entradas.len() > self.opciones.max_entradas
            || self.bytes_totales > self.opciones.max_bytes
        {
            let (_, desalojada) = self.entradas.remove(0);
            self.bytes_totales -= desalojada.contenido.len();
        }
    }
}

/// `_safe_validator`: un validador que no se puede usar para partir la caché es `None`.
#[must_use]
pub fn validador_seguro(valor: Option<&str>) -> Option<String> {
    let valor = valor?;
    if valor.is_empty() || valor.len() > 1_024 {
        return None;
    }
    if valor
        .chars()
        .any(|caracter| u32::from(caracter) < 32 || u32::from(caracter) == 127)
    {
        return None;
    }
    Some(valor.to_owned())
}

/// `_cache_permitted`: si una respuesta se puede guardar, mirando `Cache-Control` y `Vary`.
#[must_use]
pub fn cache_permitida(cabeceras: &BTreeMap<String, String>) -> bool {
    let directivas = cabeceras
        .get("cache-control")
        .map(|valor| {
            valor
                .split(',')
                .map(|parte| parte.trim().to_lowercase())
                .filter(|parte| !parte.is_empty())
                .map(|parte| {
                    parte
                        .split('=')
                        .next()
                        .unwrap_or_default()
                        .trim()
                        .to_owned()
                })
                .collect::<Vec<String>>()
        })
        .unwrap_or_default();
    if directivas.iter().any(|directiva| directiva == "no-store") {
        return false;
    }
    let variaciones: Vec<String> = cabeceras
        .get("vary")
        .map(|valor| {
            valor
                .split(',')
                .map(|parte| parte.trim().to_lowercase())
                .filter(|parte| !parte.is_empty())
                .collect()
        })
        .unwrap_or_default();
    !variaciones.iter().any(|variacion| variacion == "*")
        && !variaciones
            .iter()
            .any(|variacion| CABECERAS_DEL_LLAMANTE.contains(&variacion.as_str()))
}

/// `_cache_policy`: `(se guarda, vida, admite copia obsoleta)`.
///
/// `usc.gal` contesta `no-cache, private, must-revalidate, max-age=0` a todo, así que el TTL
/// configurado es la vida real; `no-store` sigue siendo vinculante.
#[must_use]
pub fn politica_de_cache(
    cabeceras: &BTreeMap<String, String>,
    ttl_configurado: f64,
) -> (bool, f64, bool) {
    (cache_permitida(cabeceras), ttl_configurado, true)
}

/// `public_cache_summary`: el resumen sin secretos que va en la respuesta MCP.
#[must_use]
pub fn resumen_de_cache(metadatos: &[Metadatos]) -> Value {
    if metadatos.is_empty() {
        return json!({
            "status": "not_used",
            "hit": false,
            "hit_count": 0,
            "resource_count": 0,
            "status_counts": {"fresh": 0, "revalidated": 0, "degraded": 0},
            "fetched_at": null,
            "validated_at": null,
            "age_seconds": null,
            "ttl_seconds": null,
            "final_url": null,
            "degraded_reason": null,
            "resources": [],
            "resources_truncated": false,
        });
    }
    let prioridad = |estado: Estado| match estado {
        Estado::Fresca => 0,
        Estado::Revalidada => 1,
        Estado::Degradada => 2,
    };
    let peor = metadatos
        .iter()
        .map(|item| item.estado)
        .max_by_key(|estado| prioridad(*estado))
        .unwrap_or(Estado::Fresca);
    let mut motivos: Vec<&str> = Vec::new();
    for item in metadatos {
        if let Some(motivo) = item.motivo_degradado.as_deref()
            && !motivos.contains(&motivo)
        {
            motivos.push(motivo);
        }
    }
    let degradadas: Vec<&Metadatos> = metadatos
        .iter()
        .filter(|item| item.estado == Estado::Degradada)
        .collect();
    let visibles: Vec<Value> = degradadas
        .iter()
        .take(20)
        .map(|item| item.resumen_json())
        .collect();
    let cuenta = |estado: Estado| {
        metadatos
            .iter()
            .filter(|item| item.estado == estado)
            .count()
    };
    let mut por_estado = Map::new();
    for estado in [Estado::Fresca, Estado::Revalidada, Estado::Degradada] {
        por_estado.insert(String::from(estado.nombre()), json!(cuenta(estado)));
    }
    let mut maxima_obtencion = String::new();
    let mut maxima_validacion = String::new();
    for item in metadatos {
        if item.obtenida_en > maxima_obtencion {
            maxima_obtencion.clone_from(&item.obtenida_en);
        }
        if item.validada_en > maxima_validacion {
            maxima_validacion.clone_from(&item.validada_en);
        }
    }
    let edad = metadatos
        .iter()
        .map(|item| item.edad_segundos)
        .fold(f64::NEG_INFINITY, f64::max);
    let ttl = metadatos
        .iter()
        .map(|item| item.ttl_segundos)
        .fold(f64::INFINITY, f64::min);
    json!({
        "status": peor.nombre(),
        "hit": metadatos.iter().all(|item| item.exito_cache),
        "hit_count": metadatos.iter().filter(|item| item.exito_cache).count(),
        "resource_count": metadatos.len(),
        "status_counts": Value::Object(por_estado),
        "fetched_at": maxima_obtencion,
        "validated_at": maxima_validacion,
        "age_seconds": redondear(edad, 3),
        "ttl_seconds": ttl,
        "final_url": if metadatos.len() == 1 {
            Value::String(metadatos[0].url_final.clone())
        } else {
            Value::Null
        },
        "degraded_reason": if motivos.is_empty() {
            Value::Null
        } else {
            Value::String(motivos.join("; "))
        },
        "resources": visibles,
        "resources_truncated": visibles.len() < degradadas.len(),
    })
}

/// `round(valor, decimales)` de Python, para los segundos.
#[must_use]
pub fn redondear(valor: f64, decimales: u32) -> f64 {
    let factor = 10_f64.powi(i32::try_from(decimales).unwrap_or(0));
    (valor * factor).round() / factor
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn cabeceras(pares: &[(&str, &str)]) -> BTreeMap<String, String> {
        pares
            .iter()
            .map(|(clave, valor)| ((*clave).to_owned(), (*valor).to_owned()))
            .collect()
    }

    fn cache() -> CachePublica {
        CachePublica::nueva(Opciones::default()).expect("opciones por defecto válidas")
    }

    fn guardar(cache: &mut CachePublica, url: &str, cuerpo: &[u8], ahora: f64) {
        let respuesta = cache.candidata(
            url,
            url,
            cuerpo.to_vec(),
            &cabeceras(&[("content-type", "text/html; charset=utf-8")]),
            false,
            "2025-12-15T10:00:00+00:00",
        );
        cache.comprometer(&respuesta, ahora);
    }

    #[test]
    fn rechaza_configuraciones_fuera_de_rango() {
        let opciones = Opciones {
            ttl_segundos: -1.0,
            ..Opciones::default()
        };
        assert_eq!(
            CachePublica::nueva(opciones)
                .expect_err("ttl negativo")
                .mensaje(),
            "ttl_seconds debe estar entre 0 y 86400"
        );
        assert!(
            CachePublica::nueva(Opciones {
                max_entradas: 0,
                ..Opciones::default()
            })
            .is_err()
        );
        assert!(
            CachePublica::nueva(Opciones {
                max_bytes: 0,
                ..Opciones::default()
            })
            .is_err()
        );
    }

    #[test]
    fn una_entrada_es_fresca_hasta_su_ttl_y_luego_no() {
        let mut cache = cache();
        guardar(&mut cache, "https://www.usc.gal/a", b"hola", 100.0);
        let fresca = cache
            .fresca("https://www.usc.gal/a", 200.0)
            .expect("fresca");
        assert_eq!(fresca.metadatos.estado, Estado::Fresca);
        assert!(fresca.metadatos.exito_cache);
        assert_eq!(fresca.contenido, b"hola".to_vec());
        assert!(cache.fresca("https://www.usc.gal/a", 500.0).is_none());
    }

    #[test]
    fn una_copia_caducada_solo_sirve_para_un_fallo_transitorio() {
        let mut cache = cache();
        guardar(&mut cache, "https://www.usc.gal/a", b"hola", 0.0);
        // Dentro del margen: se sirve marcada como degradada.
        let degradada = cache
            .degradada(
                "https://www.usc.gal/a",
                "fallo transitorio de transporte",
                400.0,
            )
            .expect("degradada");
        assert_eq!(degradada.metadatos.estado, Estado::Degradada);
        assert_eq!(
            degradada.metadatos.motivo_degradado.as_deref(),
            Some("fallo transitorio de transporte")
        );
        // Pasado el margen de stale-if-error, no hay nada que servir.
        assert!(
            cache
                .degradada("https://www.usc.gal/a", "fallo", 5_000.0)
                .is_none()
        );
    }

    #[test]
    fn no_store_no_se_guarda_y_ttl_cero_desactiva_la_cache() {
        let mut cache = cache();
        let respuesta = cache.candidata(
            "https://www.usc.gal/a",
            "https://www.usc.gal/a",
            b"x".to_vec(),
            &cabeceras(&[("cache-control", "no-store")]),
            false,
            "2025-12-15T10:00:00+00:00",
        );
        assert!(!respuesta.guardable);
        cache.comprometer(&respuesta, 0.0);
        assert_eq!(cache.cuantas_entradas(), 0);

        let mut sin_cache = CachePublica::nueva(Opciones {
            ttl_segundos: 0.0,
            ..Opciones::default()
        })
        .expect("ttl cero es válido");
        guardar(&mut sin_cache, "https://www.usc.gal/b", b"y", 0.0);
        assert!(sin_cache.fresca("https://www.usc.gal/b", 1.0).is_none());
    }

    #[test]
    fn un_vary_del_llamante_no_se_guarda() {
        assert!(!cache_permitida(&cabeceras(&[("vary", "accept")])));
        assert!(!cache_permitida(&cabeceras(&[("vary", "Accept")])));
        assert!(!cache_permitida(&cabeceras(&[(
            "vary",
            "x-requested-with"
        )])));
        assert!(!cache_permitida(&cabeceras(&[("vary", "*")])));
        assert!(cache_permitida(&cabeceras(&[("vary", "accept-encoding")])));
        assert!(cache_permitida(&cabeceras(&[(
            "cache-control",
            "private, max-age=0"
        )])));
    }

    #[test]
    fn desaloja_por_numero_de_entradas_y_por_bytes() {
        let mut cache = CachePublica::nueva(Opciones {
            max_entradas: 2,
            ..Opciones::default()
        })
        .expect("válidas");
        guardar(&mut cache, "https://www.usc.gal/a", b"a", 0.0);
        guardar(&mut cache, "https://www.usc.gal/b", b"b", 0.0);
        guardar(&mut cache, "https://www.usc.gal/c", b"c", 0.0);
        assert_eq!(cache.cuantas_entradas(), 2);
        assert!(cache.fresca("https://www.usc.gal/a", 1.0).is_none());
        assert!(cache.fresca("https://www.usc.gal/c", 1.0).is_some());

        let mut por_bytes = CachePublica::nueva(Opciones {
            max_bytes: 4,
            ..Opciones::default()
        })
        .expect("válidas");
        guardar(&mut por_bytes, "https://www.usc.gal/a", b"123", 0.0);
        guardar(&mut por_bytes, "https://www.usc.gal/b", b"456", 0.0);
        assert_eq!(por_bytes.bytes_totales(), 3);
        assert!(por_bytes.fresca("https://www.usc.gal/a", 1.0).is_none());
    }

    #[test]
    fn pide_validacion_condicional_y_revalida() {
        let mut cache = cache();
        let respuesta = cache.candidata(
            "https://www.usc.gal/a",
            "https://www.usc.gal/a",
            b"hola".to_vec(),
            &cabeceras(&[
                ("content-type", "text/html"),
                ("etag", "\"abc\""),
                ("last-modified", "Mon, 01 Dec 2025 10:00:00 GMT"),
            ]),
            false,
            "2025-12-15T10:00:00+00:00",
        );
        cache.comprometer(&respuesta, 0.0);
        let condicionales = cache.condicionales("https://www.usc.gal/a");
        assert_eq!(
            condicionales.get("If-None-Match").map(String::as_str),
            Some("\"abc\"")
        );
        let revalidada = cache
            .revalidada(
                "https://www.usc.gal/a",
                None,
                false,
                "2025-12-15T11:00:00+00:00",
                600.0,
            )
            .expect("hay entrada");
        assert_eq!(revalidada.metadatos.estado, Estado::Revalidada);
        assert_eq!(revalidada.contenido, b"hola".to_vec());
        // Tras revalidar, vuelve a estar fresca sin pedirla otra vez.
        assert!(cache.fresca("https://www.usc.gal/a", 700.0).is_some());
        assert!(
            cache
                .revalidada("https://www.usc.gal/otra", None, false, "x", 1.0)
                .is_err()
        );
    }

    #[test]
    fn un_validador_que_parte_la_cache_no_se_usa() {
        assert_eq!(validador_seguro(Some("")), None);
        assert_eq!(validador_seguro(Some("con\u{1}control")), None);
        assert_eq!(validador_seguro(Some(&"x".repeat(1_025))), None);
        assert_eq!(
            validador_seguro(Some("W/\"abc\"")),
            Some("W/\"abc\"".to_owned())
        );
    }

    #[test]
    fn el_resumen_sin_metadatos_lo_dice() {
        let resumen = resumen_de_cache(&[]);
        assert_eq!(resumen["status"], json!("not_used"));
        assert_eq!(resumen["resource_count"], json!(0));
        assert_eq!(resumen["resources"], json!([]));
    }

    #[test]
    fn el_resumen_ensenia_solo_lo_degradado_y_cuenta_estados() {
        let mut cache = cache();
        guardar(&mut cache, "https://www.usc.gal/a", b"a", 0.0);
        let fresca = cache.fresca("https://www.usc.gal/a", 10.0).expect("fresca");
        let degradada = cache
            .degradada("https://www.usc.gal/a", "fallo transitorio", 400.0)
            .expect("degradada");
        let resumen = resumen_de_cache(&[fresca.metadatos, degradada.metadatos]);
        assert_eq!(resumen["status"], json!("degraded"));
        assert_eq!(resumen["resource_count"], json!(2));
        assert_eq!(resumen["status_counts"]["fresh"], json!(1));
        assert_eq!(resumen["status_counts"]["degraded"], json!(1));
        assert_eq!(resumen["degraded_reason"], json!("fallo transitorio"));
        assert_eq!(resumen["resources"].as_array().map(Vec::len), Some(1));
        assert_eq!(resumen["resources_truncated"], json!(false));
        assert_eq!(resumen["hit"], json!(true));
    }
}
