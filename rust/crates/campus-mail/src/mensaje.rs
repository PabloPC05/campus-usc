//! Los tipos del contrato: mensaje, dirección, adjunto y carpeta.
//!
//! El contrato acepta o rechaza `serde_json::Value`, porque es lo que viaja por el cable y lo que un
//! motor externo entrega. Estos tipos existen para el otro lado: para que un adaptador construya
//! datos sin equivocarse en un nombre de campo, y para que las pruebas se lean.
//!
//! La autoridad sigue siendo [`crate::contrato`]: [`Mensaje::desde_json`] valida con el contrato
//! antes de extraer, así que un `Value` que no cumple no se convierte en un tipo.

use serde_json::{Map, Value, json};

use crate::contrato::{ContratoIncumplido, validar_mensaje};

/// Una dirección de correo con su nombre visible opcional.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Direccion {
    /// El nombre que se muestra, si lo trae.
    pub nombre: Option<String>,
    /// La dirección, que es obligatoria.
    pub direccion: String,
}

impl Direccion {
    /// Una dirección sin nombre visible.
    #[must_use]
    pub fn nueva(direccion: impl Into<String>) -> Self {
        Self {
            nombre: None,
            direccion: direccion.into(),
        }
    }

    /// La misma dirección con un nombre visible.
    #[must_use]
    pub fn con_nombre(mut self, nombre: impl Into<String>) -> Self {
        self.nombre = Some(nombre.into());
        self
    }

    /// Cómo se escribe: `Nombre <a@b>` o `a@b`.
    #[must_use]
    pub fn como_texto(&self) -> String {
        match &self.nombre {
            Some(nombre) if !nombre.is_empty() => format!("{nombre} <{}>", self.direccion),
            _ => self.direccion.clone(),
        }
    }

    /// La forma del contrato: `{name?, address}`.
    #[must_use]
    pub fn a_json(&self) -> Value {
        let mut mapa = Map::new();
        if let Some(nombre) = &self.nombre {
            mapa.insert("name".to_owned(), Value::String(nombre.clone()));
        }
        mapa.insert("address".to_owned(), Value::String(self.direccion.clone()));
        Value::Object(mapa)
    }

    /// Lee una dirección que ya pasó el contrato.
    ///
    /// # Errors
    ///
    /// [`ContratoIncumplido`] si no es un objeto o si le falta `address`.
    pub fn desde_json(valor: &Value) -> Result<Self, ContratoIncumplido> {
        crate::contrato::validar_direccion(valor)?;
        let mapa = valor.as_object().ok_or_else(|| {
            ContratoIncumplido::nuevo("cada dirección es un objeto {name?, address}")
        })?;
        Ok(Self {
            nombre: mapa.get("name").and_then(Value::as_str).map(str::to_owned),
            direccion: mapa
                .get("address")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
        })
    }
}

/// Un adjunto. `incrustado` distingue la firma en línea del archivo que alguien mandó.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Adjunto {
    /// El nombre tal como lo escribió el remitente, sin sanear.
    pub nombre: String,
    /// El tipo MIME, si lo trae.
    pub tipo: Option<String>,
    /// El tamaño en bytes que declara el propio mensaje.
    pub bytes: usize,
    /// Verdadero si es una imagen incrustada en el cuerpo y no un adjunto que se descarga.
    pub incrustado: bool,
    /// La posición en el mensaje, que es lo que se pide para descargarlo.
    pub indice: usize,
}

impl Adjunto {
    /// La forma del contrato.
    #[must_use]
    pub fn a_json(&self) -> Value {
        let mut mapa = Map::new();
        mapa.insert("nombre".to_owned(), Value::String(self.nombre.clone()));
        if let Some(tipo) = &self.tipo {
            mapa.insert("tipo".to_owned(), Value::String(tipo.clone()));
        }
        mapa.insert("bytes".to_owned(), json!(self.bytes));
        mapa.insert("incrustado".to_owned(), Value::Bool(self.incrustado));
        mapa.insert("indice".to_owned(), json!(self.indice));
        Value::Object(mapa)
    }

    /// Si de verdad es un adjunto: la firma en línea no cuenta (regla de la auditoría).
    #[must_use]
    pub fn cuenta_como_adjunto(&self) -> bool {
        !self.incrustado
    }
}

/// El resumen de un mensaje, que es lo que devuelve una búsqueda.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mensaje {
    /// El identificador estable del mensaje.
    pub id: String,
    /// La cuenta a la que pertenece.
    pub cuenta: String,
    /// El alias de la carpeta en la que está, si se conoce.
    pub carpeta: Option<String>,
    /// El asunto, que puede faltar.
    pub asunto: Option<String>,
    /// Quién lo manda.
    pub de: Vec<Direccion>,
    /// A quién va.
    pub para: Vec<Direccion>,
    /// La fecha en ISO 8601, con su desfase.
    pub fecha: String,
    /// El principio del cuerpo, ya en texto.
    pub extracto: Option<String>,
    /// Si está leído.
    pub leido: bool,
    /// Los adjuntos, con la firma incrustada marcada.
    pub adjuntos: Vec<Adjunto>,
    /// El hilo al que pertenece, si sus cabeceras lo permiten.
    pub hilo: Option<String>,
}

impl Mensaje {
    /// Los adjuntos que cuentan como adjunto de verdad: sin las imágenes de la firma.
    #[must_use]
    pub fn adjuntos_de_verdad(&self) -> Vec<&Adjunto> {
        self.adjuntos
            .iter()
            .filter(|adjunto| adjunto.cuenta_como_adjunto())
            .collect()
    }

    /// La forma del contrato.
    #[must_use]
    pub fn a_json(&self) -> Value {
        let mut mapa = Map::new();
        mapa.insert("id".to_owned(), Value::String(self.id.clone()));
        mapa.insert("cuenta".to_owned(), Value::String(self.cuenta.clone()));
        if let Some(carpeta) = &self.carpeta {
            mapa.insert("carpeta".to_owned(), Value::String(carpeta.clone()));
        }
        if let Some(asunto) = &self.asunto {
            mapa.insert("asunto".to_owned(), Value::String(asunto.clone()));
        }
        mapa.insert(
            "de".to_owned(),
            Value::Array(self.de.iter().map(Direccion::a_json).collect()),
        );
        mapa.insert(
            "para".to_owned(),
            Value::Array(self.para.iter().map(Direccion::a_json).collect()),
        );
        mapa.insert("fecha".to_owned(), Value::String(self.fecha.clone()));
        if let Some(extracto) = &self.extracto {
            mapa.insert("extracto".to_owned(), Value::String(extracto.clone()));
        }
        mapa.insert("leido".to_owned(), json!(u8::from(self.leido)));
        mapa.insert(
            "adjuntos".to_owned(),
            Value::Array(self.adjuntos.iter().map(Adjunto::a_json).collect()),
        );
        if let Some(hilo) = &self.hilo {
            mapa.insert("hilo".to_owned(), Value::String(hilo.clone()));
        }
        Value::Object(mapa)
    }

    /// Lee un mensaje que ya pasó el contrato.
    ///
    /// # Errors
    ///
    /// [`ContratoIncumplido`] si el valor no cumple [`validar_mensaje`].
    pub fn desde_json(valor: &Value) -> Result<Self, ContratoIncumplido> {
        validar_mensaje(valor)?;
        let mapa = valor
            .as_object()
            .ok_or_else(|| ContratoIncumplido::nuevo("un mensaje tiene que ser un objeto"))?;
        let texto = |nombre: &str| mapa.get(nombre).and_then(Value::as_str).map(str::to_owned);
        let direcciones = |nombre: &str| -> Result<Vec<Direccion>, ContratoIncumplido> {
            match mapa.get(nombre).and_then(Value::as_array) {
                Some(lista) => lista.iter().map(Direccion::desde_json).collect(),
                None => Ok(Vec::new()),
            }
        };
        let adjuntos = match mapa.get("adjuntos").and_then(Value::as_array) {
            Some(lista) => lista
                .iter()
                .map(adjunto_desde_json)
                .collect::<Result<Vec<_>, _>>()?,
            None => Vec::new(),
        };
        Ok(Self {
            id: texto("id").unwrap_or_default(),
            cuenta: texto("cuenta").unwrap_or_default(),
            carpeta: texto("carpeta"),
            asunto: texto("asunto"),
            de: direcciones("de")?,
            para: direcciones("para")?,
            fecha: texto("fecha").unwrap_or_default(),
            extracto: texto("extracto"),
            leido: mapa.get("leido").and_then(Value::as_i64).unwrap_or(0) != 0,
            adjuntos,
            hilo: texto("hilo"),
        })
    }
}

/// La respuesta de `leer`: el mensaje con su cuerpo, y **sin** los campos del resumen.
///
/// El contrato cierra la raíz de cada operación por separado, y `leer` no admite `carpeta` ni
/// `leido`: son del resumen de una búsqueda. Un tipo propio evita que un adaptador los cuele por
/// copiar el resumen entero, que es exactamente el fallo que encontró la prueba de contrato.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lectura {
    /// El identificador del mensaje.
    pub id: String,
    /// La cuenta a la que pertenece.
    pub cuenta: String,
    /// El asunto, si lo trae.
    pub asunto: Option<String>,
    /// Quién lo manda.
    pub de: Vec<Direccion>,
    /// A quién va.
    pub para: Vec<Direccion>,
    /// La fecha en ISO 8601.
    pub fecha: String,
    /// El cuerpo ya saneado.
    pub texto: String,
    /// El HTML reducido, si el mensaje traía HTML.
    pub html: Option<String>,
    /// Los adjuntos, con la firma marcada.
    pub adjuntos: Vec<Adjunto>,
    /// El hilo, si sus cabeceras lo permiten.
    pub hilo: Option<String>,
}

impl Lectura {
    /// La forma del contrato, con `content_is_untrusted` siempre en verdadero.
    #[must_use]
    pub fn a_json(&self) -> Value {
        let mut mapa = Map::new();
        mapa.insert("id".to_owned(), Value::String(self.id.clone()));
        mapa.insert("cuenta".to_owned(), Value::String(self.cuenta.clone()));
        if let Some(asunto) = &self.asunto {
            mapa.insert("asunto".to_owned(), Value::String(asunto.clone()));
        }
        mapa.insert(
            "de".to_owned(),
            Value::Array(self.de.iter().map(Direccion::a_json).collect()),
        );
        mapa.insert(
            "para".to_owned(),
            Value::Array(self.para.iter().map(Direccion::a_json).collect()),
        );
        mapa.insert("fecha".to_owned(), Value::String(self.fecha.clone()));
        mapa.insert("texto".to_owned(), Value::String(self.texto.clone()));
        if let Some(html) = &self.html {
            mapa.insert("html".to_owned(), Value::String(html.clone()));
        }
        mapa.insert(
            "adjuntos".to_owned(),
            Value::Array(self.adjuntos.iter().map(Adjunto::a_json).collect()),
        );
        if let Some(hilo) = &self.hilo {
            mapa.insert("hilo".to_owned(), Value::String(hilo.clone()));
        }
        mapa.insert("content_is_untrusted".to_owned(), Value::Bool(true));
        Value::Object(mapa)
    }
}

fn adjunto_desde_json(valor: &Value) -> Result<Adjunto, ContratoIncumplido> {
    let mapa = valor
        .as_object()
        .ok_or_else(|| ContratoIncumplido::nuevo("un adjunto tiene que ser un objeto"))?;
    Ok(Adjunto {
        nombre: mapa
            .get("nombre")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        tipo: mapa.get("tipo").and_then(Value::as_str).map(str::to_owned),
        bytes: mapa
            .get("bytes")
            .and_then(Value::as_u64)
            .and_then(|bytes| usize::try_from(bytes).ok())
            .unwrap_or_default(),
        incrustado: mapa
            .get("incrustado")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        indice: mapa
            .get("indice")
            .and_then(Value::as_u64)
            .and_then(|indice| usize::try_from(indice).ok())
            .unwrap_or_default(),
    })
}

/// Una carpeta con su alias estable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Carpeta {
    /// El alias del contrato, si la carpeta es una de las conocidas.
    pub alias: Option<String>,
    /// El nombre visible que da el proveedor.
    pub nombre: String,
    /// Cuántos mensajes sin leer declara el proveedor.
    pub mensajes_sin_leer: Option<u64>,
}

impl Carpeta {
    /// La forma del contrato: `{alias?, nombre, mensajes_sin_leer?}`.
    #[must_use]
    pub fn a_json(&self) -> Value {
        let mut mapa = Map::new();
        if let Some(alias) = &self.alias {
            mapa.insert("alias".to_owned(), Value::String(alias.clone()));
        }
        mapa.insert("nombre".to_owned(), Value::String(self.nombre.clone()));
        if let Some(sin_leer) = self.mensajes_sin_leer {
            mapa.insert("mensajes_sin_leer".to_owned(), json!(sin_leer));
        }
        Value::Object(mapa)
    }

    /// El alias que corresponde al uso especial que declara IMAP, si toca.
    ///
    /// Los valores llegan como los da el servidor (`\Inbox`, `\Sent`, `\Drafts`, `\Archive`,
    /// `\Junk`, `\Trash`, `\Flagged`), sin distinguir mayúsculas.
    #[must_use]
    pub fn alias_de_uso(uso: &str) -> Option<&'static str> {
        match uso
            .trim()
            .trim_start_matches('\\')
            .to_ascii_lowercase()
            .as_str()
        {
            "inbox" | "all" => Some("entrada"),
            "sent" | "sentmail" | "sentitems" => Some("enviados"),
            "drafts" => Some("borradores"),
            "archive" | "allmail" => Some("archivo"),
            "junk" | "spam" => Some("spam"),
            "trash" | "deleted" | "deleteditems" => Some("papelera"),
            "flagged" | "starred" => Some("destacados"),
            _ => None,
        }
    }

    /// El alias del contrato para un nombre de carpeta de Graph.
    #[must_use]
    pub fn alias_de_nombre(nombre: &str) -> Option<&'static str> {
        match nombre.trim().to_ascii_lowercase().as_str() {
            "inbox" | "entrada" => Some("entrada"),
            "sentitems" | "sent" | "enviados" => Some("enviados"),
            "drafts" | "borradores" => Some("borradores"),
            "archive" | "archivo" => Some("archivo"),
            "junkemail" | "spam" => Some("spam"),
            "deleteditems" | "papelera" => Some("papelera"),
            "destacados" | "flagged" => Some("destacados"),
            _ => None,
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::contrato::{Operacion, validar_respuesta};

    #[test]
    fn un_mensaje_construido_pasa_el_contrato_y_vuelve() {
        let mensaje = Mensaje {
            id: "usc.test.g.1".to_owned(),
            cuenta: "alumno@usc.test".to_owned(),
            carpeta: Some("entrada".to_owned()),
            asunto: Some("Acta de la reunión".to_owned()),
            de: vec![Direccion::nueva("coordinacion@usc.test").con_nombre("Coordinación")],
            para: vec![Direccion::nueva("alumno@usc.test")],
            fecha: "2026-02-03T09:15:00+01:00".to_owned(),
            extracto: Some("Adjunto el acta.".to_owned()),
            leido: false,
            adjuntos: vec![
                Adjunto {
                    nombre: "acta.pdf".to_owned(),
                    tipo: Some("application/pdf".to_owned()),
                    bytes: 182_734,
                    incrustado: false,
                    indice: 0,
                },
                Adjunto {
                    nombre: "firma.png".to_owned(),
                    tipo: Some("image/png".to_owned()),
                    bytes: 4_096,
                    incrustado: true,
                    indice: 1,
                },
            ],
            hilo: Some("usc.test:9a1b2c3d4e".to_owned()),
        };
        let json = mensaje.a_json();
        validar_respuesta(Operacion::Buscar, &json!({ "mensajes": [json.clone()] }))
            .expect("el mensaje construido cumple el contrato");
        assert_eq!(Mensaje::desde_json(&json).expect("vuelve"), mensaje);
        assert_eq!(mensaje.adjuntos_de_verdad().len(), 1);
    }

    #[test]
    fn el_uso_especial_de_imap_se_traduce_a_los_alias_del_contrato() {
        assert_eq!(Carpeta::alias_de_uso("\\Inbox"), Some("entrada"));
        assert_eq!(Carpeta::alias_de_uso("\\Sent"), Some("enviados"));
        assert_eq!(Carpeta::alias_de_uso("\\Junk"), Some("spam"));
        assert_eq!(Carpeta::alias_de_uso("\\Trash"), Some("papelera"));
        assert_eq!(Carpeta::alias_de_uso("\\Flagged"), Some("destacados"));
        assert_eq!(Carpeta::alias_de_uso("\\Rareza"), None);
        assert_eq!(Carpeta::alias_de_nombre("SentItems"), Some("enviados"));
        assert_eq!(Carpeta::alias_de_nombre("JunkEmail"), Some("spam"));
    }

    #[test]
    fn una_direccion_se_escribe_como_la_escribe_correo() {
        assert_eq!(
            Direccion::nueva("a@usc.test")
                .con_nombre("Ana")
                .como_texto(),
            "Ana <a@usc.test>"
        );
        assert_eq!(Direccion::nueva("a@usc.test").como_texto(), "a@usc.test");
    }
}
