//! Adjuntos declarados por digesto, con límites, y su re-verificación antes de enviar.
//!
//! Este lote no anuncia ninguna herramienta con adjuntos, y eso es deliberado: las escrituras con
//! ficheros del oráculo (`replace_submission_files`, `reply_forum_post` con adjuntos) necesitan el
//! formulario HTML con `sesskey`, que es scraping con cookies y queda fuera del alcance del piloto.
//! El modelo entra ahora, probado, porque **es** la condición para que el lote siguiente pueda
//! existir: un adjunto se aprueba por nombre, tamaño y SHA-256, y justo antes de enviarlo se vuelve
//! a calcular el digesto para que nadie cambie el contenido entre la aprobación y el envío.
//!
//! Las reglas son las de `local_files.py` y `_capture_confirmed_uploads` de #34: como mucho 20
//! ficheros, nombres sin separadores ni caracteres de control, nombres únicos sin distinguir
//! mayúsculas, y un total que no pase del límite configurado (50 MiB por defecto).

use serde_json::{Value, json};

use crate::digesto::sha256_hex;
use crate::error::ErrorEscritura;

/// Cuántos ficheros admite una operación, igual que el oráculo.
pub const MAX_FICHEROS: usize = 20;
/// El límite de subida del oráculo (`settings.max_upload_bytes`), aplicado por fichero y al total.
pub const MAX_BYTES_POR_DEFECTO: u64 = 50 * 1024 * 1024;
/// Longitud máxima del nombre, en bytes UTF-8.
pub const LONGITUD_MAXIMA_NOMBRE: usize = 255;

/// Un fichero aprobado por su huella, nunca por su ruta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Adjunto {
    nombre: String,
    tipo_media: String,
    tamano: u64,
    sha256: String,
}

impl Adjunto {
    /// Declara un adjunto con su huella. La ruta, si la hubo, no entra aquí a propósito: el motor
    /// no lee el disco.
    #[must_use]
    pub fn nuevo(
        nombre: impl Into<String>,
        tipo_media: impl Into<String>,
        tamano: u64,
        sha256: impl Into<String>,
    ) -> Self {
        Self {
            nombre: nombre.into(),
            tipo_media: tipo_media.into(),
            tamano,
            sha256: sha256.into(),
        }
    }

    /// El nombre visible del fichero.
    #[must_use]
    pub fn nombre(&self) -> &str {
        &self.nombre
    }

    /// El tipo declarado (`text/plain`, `application/pdf`, …).
    #[must_use]
    pub fn tipo_media(&self) -> &str {
        if self.tipo_media.is_empty() {
            "application/octet-stream"
        } else {
            &self.tipo_media
        }
    }

    /// El tamaño declarado, en bytes.
    #[must_use]
    pub fn tamano(&self) -> u64 {
        self.tamano
    }

    /// El SHA-256 declarado, en hexadecimal minúscula.
    #[must_use]
    pub fn sha256(&self) -> &str {
        &self.sha256
    }

    /// El adjunto como JSON, para el contexto de la vista previa y el digesto del token.
    #[must_use]
    pub fn json(&self) -> Value {
        json!({
            "filename": self.nombre,
            "media_type": self.tipo_media(),
            "size": self.tamano,
            "sha256": self.sha256,
        })
    }
}

/// Los topes de una operación con adjuntos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LimitesAdjuntos {
    /// Cuántos ficheros, como mucho.
    pub max_ficheros: usize,
    /// Bytes por fichero.
    pub max_bytes_por_fichero: u64,
    /// Bytes del conjunto.
    pub max_bytes_total: u64,
}

impl Default for LimitesAdjuntos {
    fn default() -> Self {
        Self {
            max_ficheros: MAX_FICHEROS,
            max_bytes_por_fichero: MAX_BYTES_POR_DEFECTO,
            max_bytes_total: MAX_BYTES_POR_DEFECTO,
        }
    }
}

/// Valida la lista que se va a aprobar: nombres, unicidad, tamaños y forma del digesto.
///
/// # Errors
///
/// [`ErrorEscritura::Peticion`] con el texto del oráculo si algo no cumple.
pub fn validar(adjuntos: &[Adjunto], limites: LimitesAdjuntos) -> Result<(), ErrorEscritura> {
    if adjuntos.len() > limites.max_ficheros {
        return Err(ErrorEscritura::Peticion(format!(
            "No se pueden adjuntar más de {} archivos en una operación",
            limites.max_ficheros
        )));
    }
    let mut nombres: Vec<String> = Vec::with_capacity(adjuntos.len());
    let mut total = 0u64;
    for adjunto in adjuntos {
        valida_nombre(adjunto.nombre())?;
        let plegado = adjunto.nombre().to_lowercase();
        if nombres.contains(&plegado) {
            return Err(ErrorEscritura::Peticion(
                "Los nombres de archivo deben ser únicos (sin distinguir mayúsculas)".to_owned(),
            ));
        }
        nombres.push(plegado);
        if adjunto.sha256().len() != 64
            || !adjunto
                .sha256()
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit())
        {
            return Err(ErrorEscritura::Peticion(
                "Cada adjunto necesita un SHA-256 hexadecimal de 64 caracteres".to_owned(),
            ));
        }
        if adjunto.tamano() > limites.max_bytes_por_fichero {
            return Err(ErrorEscritura::Peticion(
                "Los archivos superan el límite de subida configurado".to_owned(),
            ));
        }
        total = total.saturating_add(adjunto.tamano());
        if total > limites.max_bytes_total {
            return Err(ErrorEscritura::Peticion(
                "Los archivos superan el límite de subida configurado".to_owned(),
            ));
        }
    }
    Ok(())
}

/// Los nombres que llegan del cable, validados como conjunto antes de leer nada.
///
/// # Errors
///
/// [`ErrorEscritura::Peticion`] si la lista está vacía, pasa del tope o repite un nombre.
pub fn validar_nombres(nombres: &[String], limites: LimitesAdjuntos) -> Result<(), ErrorEscritura> {
    if nombres.is_empty() {
        return Err(ErrorEscritura::Peticion(
            "files debe contener al menos un archivo".to_owned(),
        ));
    }
    if nombres.len() > limites.max_ficheros {
        return Err(ErrorEscritura::Peticion(format!(
            "No se pueden adjuntar más de {} archivos en una operación",
            limites.max_ficheros
        )));
    }
    let mut vistos: Vec<String> = Vec::with_capacity(nombres.len());
    for nombre in nombres {
        valida_nombre(nombre)?;
        let plegado = nombre.to_lowercase();
        if vistos.contains(&plegado) {
            return Err(ErrorEscritura::Peticion(
                "Los nombres de archivo deben ser únicos (sin distinguir mayúsculas)".to_owned(),
            ));
        }
        vistos.push(plegado);
    }
    Ok(())
}

/// Declara el conjunto leyendo los bytes una vez: tamaño y SHA-256 salen de lo que hay.
///
/// Es la vista previa de una entrega con archivos: los nombres vienen del cable y el digesto se
/// calcula aquí, para que el token se ligue a lo que hay *ahora*. En la ejecución se vuelve a pedir
/// y se compara con esto ([`verificar_con_fuente`]).
///
/// # Errors
///
/// [`ErrorEscritura::Peticion`] si un nombre no vale, si la fuente no puede leerlo o si el conjunto
/// pasa de los topes.
pub fn desde_fuente(
    nombres: &[String],
    fuente: &dyn FuenteContenido,
    limites: LimitesAdjuntos,
) -> Result<Vec<Adjunto>, ErrorEscritura> {
    validar_nombres(nombres, limites)?;
    let mut adjuntos = Vec::with_capacity(nombres.len());
    let mut total = 0u64;
    for nombre in nombres {
        let contenido = fuente.leer(nombre)?;
        let tamano = u64::try_from(contenido.len()).expect("un fichero cabe en u64");
        if tamano > limites.max_bytes_por_fichero {
            return Err(ErrorEscritura::Peticion(
                "Los archivos superan el límite de subida configurado".to_owned(),
            ));
        }
        total = total.saturating_add(tamano);
        if total > limites.max_bytes_total {
            return Err(ErrorEscritura::Peticion(
                "Los archivos superan el límite de subida configurado".to_owned(),
            ));
        }
        adjuntos.push(Adjunto::nuevo(
            nombre.clone(),
            "",
            tamano,
            sha256_hex(&contenido),
        ));
    }
    Ok(adjuntos)
}

/// Un adjunto declarado, leído de la vista previa aprobada.
///
/// # Errors
///
/// [`ErrorEscritura::Peticion`] si el JSON no tiene la forma que escribió [`Adjunto::json`].
pub fn desde_json(valor: &Value) -> Result<Adjunto, ErrorEscritura> {
    let mapa = valor.as_object().ok_or_else(|| {
        ErrorEscritura::Peticion(
            "La lista de archivos aprobada no tiene la forma esperada.".to_owned(),
        )
    })?;
    let nombre = mapa
        .get("filename")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            ErrorEscritura::Peticion(
                "La lista de archivos aprobada no tiene `filename`.".to_owned(),
            )
        })?;
    let tamano = mapa.get("size").and_then(Value::as_u64).ok_or_else(|| {
        ErrorEscritura::Peticion("La lista de archivos aprobada no tiene `size`.".to_owned())
    })?;
    let sha256 = mapa.get("sha256").and_then(Value::as_str).ok_or_else(|| {
        ErrorEscritura::Peticion("La lista de archivos aprobada no tiene `sha256`.".to_owned())
    })?;
    let tipo = mapa
        .get("media_type")
        .and_then(Value::as_str)
        .unwrap_or_default();
    Ok(Adjunto::nuevo(nombre, tipo, tamano, sha256))
}

/// Vuelve a calcular tamaño y digesto de lo que se va a enviar.
///
/// `contenido` son los bytes reales, emparejados por nombre. Si falta un fichero, sobra uno, cambió
/// el tamaño o cambió el digesto, no se envía **nada**.
///
/// # Errors
///
/// [`ErrorEscritura::Peticion`] cuando el contenido no es exactamente el aprobado.
pub fn verificar_contenido(
    adjuntos: &[Adjunto],
    contenido: &[(&str, &[u8])],
) -> Result<(), ErrorEscritura> {
    if adjuntos.len() != contenido.len() {
        return Err(ErrorEscritura::Peticion(
            "El conjunto de archivos no es el aprobado; no se envió ningún contenido".to_owned(),
        ));
    }
    for adjunto in adjuntos {
        let Some((_, bytes)) = contenido
            .iter()
            .find(|(nombre, _)| *nombre == adjunto.nombre())
        else {
            return Err(ErrorEscritura::Peticion(
                "El conjunto de archivos no es el aprobado; no se envió ningún contenido"
                    .to_owned(),
            ));
        };
        let tamano = u64::try_from(bytes.len()).expect("un fichero cabe en u64");
        if tamano != adjunto.tamano() || sha256_hex(bytes) != adjunto.sha256() {
            return Err(ErrorEscritura::Peticion(
                "Un archivo cambió después de la confirmación; no se envió ningún contenido"
                    .to_owned(),
            ));
        }
    }
    Ok(())
}

/// La huella del conjunto, para el digesto de idempotencia (#35 D2).
#[must_use]
pub fn huella(adjuntos: &[Adjunto]) -> Value {
    Value::Array(adjuntos.iter().map(Adjunto::json).collect())
}

/// De dónde salen los bytes de un adjunto aprobado.
///
/// El crate no lee el disco ni abre ficheros: quien integra decide de dónde salen los bytes —una
/// carpeta autorizada, un área temporal, la memoria— y este trait es la única costura. Existe para
/// que la re-verificación del paso anterior se pueda hacer sin abrir una ruta nueva: los bytes se
/// piden una vez, se comparan con el tamaño y el SHA-256 aprobados y solo entonces se envían.
pub trait FuenteContenido: Send + Sync {
    /// Los bytes del fichero con ese nombre exacto.
    ///
    /// # Errors
    ///
    /// [`ErrorEscritura::Peticion`] si el fichero no está o no se puede leer.
    fn leer(&self, nombre: &str) -> Result<Vec<u8>, ErrorEscritura>;
}

/// La fuente que no tiene nada: sin ella no se envía ningún contenido.
///
/// Es el valor por defecto del motor, y la razón es la de siempre: una entrega con archivos que no
/// se pueden verificar no se envía, en vez de enviarse a ciegas.
#[derive(Debug, Clone, Copy, Default)]
pub struct SinContenido;

impl FuenteContenido for SinContenido {
    fn leer(&self, _nombre: &str) -> Result<Vec<u8>, ErrorEscritura> {
        Err(ErrorEscritura::Peticion(
            "La entrega con archivos necesita una fuente de contenido verificada; no se envió nada."
                .to_owned(),
        ))
    }
}

/// Un adjunto con los bytes que se van a enviar, ya comprobados contra su digesto.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdjuntoVerificado {
    adjunto: Adjunto,
    contenido: Vec<u8>,
}

impl AdjuntoVerificado {
    /// La declaración aprobada.
    #[must_use]
    pub fn adjunto(&self) -> &Adjunto {
        &self.adjunto
    }

    /// Los bytes exactos que se enviarán.
    #[must_use]
    pub fn contenido(&self) -> &[u8] {
        &self.contenido
    }
}

/// Pide los bytes a la fuente y los compara con lo aprobado: nombre, tamaño y SHA-256.
///
/// # Errors
///
/// [`ErrorEscritura::Peticion`] si la fuente falla, si un fichero cambió después de la confirmación
/// o si el conjunto pasa de los topes. No se envía **nada** en ese caso.
pub fn verificar_con_fuente(
    adjuntos: &[Adjunto],
    fuente: &dyn FuenteContenido,
    limites: LimitesAdjuntos,
) -> Result<Vec<AdjuntoVerificado>, ErrorEscritura> {
    let mut verificados = Vec::with_capacity(adjuntos.len());
    let mut total = 0u64;
    for adjunto in adjuntos {
        let contenido = fuente.leer(adjunto.nombre())?;
        let tamano = u64::try_from(contenido.len()).expect("un fichero cabe en u64");
        if tamano != adjunto.tamano() || sha256_hex(&contenido) != adjunto.sha256() {
            return Err(ErrorEscritura::Peticion(
                "Un archivo cambió después de la confirmación; no se envió ningún contenido"
                    .to_owned(),
            ));
        }
        if tamano > limites.max_bytes_por_fichero {
            return Err(ErrorEscritura::Peticion(
                "Los archivos superan el límite de subida configurado".to_owned(),
            ));
        }
        total = total.saturating_add(tamano);
        if total > limites.max_bytes_total {
            return Err(ErrorEscritura::Peticion(
                "Los archivos superan el límite de subida configurado".to_owned(),
            ));
        }
        verificados.push(AdjuntoVerificado {
            adjunto: adjunto.clone(),
            contenido,
        });
    }
    Ok(verificados)
}

fn valida_nombre(nombre: &str) -> Result<(), ErrorEscritura> {
    let prohibido = nombre.is_empty()
        || nombre == "."
        || nombre == ".."
        || nombre.chars().any(|caracter| {
            (caracter as u32) < 0x20 || caracter == '\u{7f}' || matches!(caracter, '/' | '\\' | ':')
        })
        || nombre.len() > LONGITUD_MAXIMA_NOMBRE;
    if prohibido {
        return Err(ErrorEscritura::Peticion(
            "El nombre del archivo no es válido para Moodle".to_owned(),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod pruebas {
    use super::{Adjunto, LimitesAdjuntos, huella, validar, verificar_contenido};
    use crate::digesto::sha256_hex;

    fn adjunto(nombre: &str, contenido: &[u8]) -> Adjunto {
        Adjunto::nuevo(
            nombre,
            "text/plain",
            contenido.len() as u64,
            sha256_hex(contenido),
        )
    }

    #[test]
    fn el_conjunto_aprobado_se_verifica_byte_a_byte() {
        let contenido = b"borrador ficticio";
        let adjuntos = [adjunto("borrador.txt", contenido)];
        assert!(validar(&adjuntos, LimitesAdjuntos::default()).is_ok());
        assert!(verificar_contenido(&adjuntos, &[("borrador.txt", contenido)]).is_ok());
        assert!(verificar_contenido(&adjuntos, &[("borrador.txt", b"otra cosa")]).is_err());
    }

    #[test]
    fn cambiar_el_conjunto_no_envia_nada() {
        let adjuntos = [adjunto("a.txt", b"a"), adjunto("b.txt", b"b")];
        assert!(verificar_contenido(&adjuntos, &[("a.txt", b"a")]).is_err());
        assert!(verificar_contenido(&adjuntos, &[("a.txt", b"a"), ("otro.txt", b"b")]).is_err());
    }

    #[test]
    fn los_nombres_y_los_topes_son_los_del_oraculo() {
        for nombre in [
            "",
            ".",
            "..",
            "carpeta/fichero.txt",
            "a\\b.txt",
            "c:d.txt",
            "nul\u{0}.txt",
        ] {
            let adjunto = Adjunto::nuevo(nombre, "", 1, sha256_hex(b"x"));
            assert!(
                validar(&[adjunto], LimitesAdjuntos::default()).is_err(),
                "{nombre:?} debería rechazarse"
            );
        }
        let duplicado = [adjunto("Acta.txt", b"1"), adjunto("acta.TXT", b"2")];
        assert!(validar(&duplicado, LimitesAdjuntos::default()).is_err());

        let limites = LimitesAdjuntos {
            max_ficheros: 1,
            ..LimitesAdjuntos::default()
        };
        assert!(validar(&[adjunto("a.txt", b"a"), adjunto("b.txt", b"b")], limites).is_err());

        let limites = LimitesAdjuntos {
            max_bytes_por_fichero: 3,
            ..LimitesAdjuntos::default()
        };
        assert!(validar(&[adjunto("a.txt", b"cuatro")], limites).is_err());
    }

    #[test]
    fn la_huella_del_conjunto_entra_en_el_digesto_de_idempotencia() {
        let uno = huella(&[adjunto("a.txt", b"a")]);
        let otro = huella(&[adjunto("a.txt", b"b")]);
        assert_ne!(uno, otro);
    }
}
