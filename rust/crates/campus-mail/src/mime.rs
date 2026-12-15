//! Un lector de MIME del tamaño justo: cabeceras, partes, texto y adjuntos.
//!
//! No pretende ser un lector de correo completo. Cubre lo que el contrato pide y lo hace con las
//! reglas que importan:
//!
//! - cabeceras desplegadas (una cabecera larga viene en varias líneas) y en minúsculas para buscar;
//! - `multipart/*` con su `boundary`, hasta tres niveles de profundidad (más que eso ya no es un
//!   correo, es una trampa);
//! - `base64` y `quoted-printable` en la parte, que es como llega el cuerpo de verdad;
//! - `text/plain` preferente y `text/html` como reserva, con su juego de caracteres;
//! - **adjunto frente a firma**: `Content-Disposition: attachment` o un nombre de fichero es un
//!   adjunto; una imagen con `Content-ID` y disposición `inline` es la firma y se marca `incrustado`.
//!
//! Los nombres de fichero llevan RFC 2047 (`=?utf-8?B?…)` y a veces `filename*=UTF-8''…`; las dos
//! formas se leen, porque un adjunto con nombre roto acaba en disco con un nombre peor.

use std::collections::BTreeMap;

use crate::codificacion::{base64_decodificar, decodificar_palabras, quoted_printable_decodificar};

/// La profundidad máxima de `multipart` que se recorre.
const MAX_PROFUNDIDAD: usize = 3;

/// Las cabeceras de un mensaje o de una parte, con el nombre en minúsculas.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Cabeceras {
    valores: Vec<(String, String)>,
}

impl Cabeceras {
    /// El primer valor de esa cabecera.
    #[must_use]
    pub fn obtener(&self, nombre: &str) -> Option<&str> {
        let buscado = nombre.to_ascii_lowercase();
        self.valores
            .iter()
            .find(|(clave, _)| *clave == buscado)
            .map(|(_, valor)| valor.as_str())
    }

    /// Todos los valores de esa cabecera, en orden.
    #[must_use]
    pub fn todas(&self, nombre: &str) -> Vec<&str> {
        let buscado = nombre.to_ascii_lowercase();
        self.valores
            .iter()
            .filter(|(clave, _)| *clave == buscado)
            .map(|(_, valor)| valor.as_str())
            .collect()
    }

    /// Cuántas cabeceras hay. Sirve para distinguir «no hay cabeceras» de «no se entendió».
    #[must_use]
    pub fn cuantas(&self) -> usize {
        self.valores.len()
    }
}

/// Una parte del mensaje ya decodificada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parte {
    /// El tipo MIME completo, en minúsculas (`text/plain`, `application/pdf`).
    pub tipo: String,
    /// La disposición declarada (`inline`, `attachment`), si la trae.
    pub disposicion: Option<String>,
    /// El nombre de fichero, ya decodificado.
    pub nombre: Option<String>,
    /// El juego de caracteres que declara la parte, si declara alguno.
    pub charset: Option<String>,
    /// El `Content-ID`, sin ángulos, si lo trae.
    pub id_contenido: Option<String>,
    /// El contenido ya decodificado de su `Content-Transfer-Encoding`.
    pub contenido: Vec<u8>,
}

impl Parte {
    /// Si es texto que se puede enseñar como cuerpo.
    #[must_use]
    pub fn es_texto(&self) -> bool {
        self.tipo == "text/plain" || self.tipo == "text/html"
    }

    /// Si cuenta como adjunto de verdad: no es texto y no es una imagen de la firma.
    #[must_use]
    pub fn es_adjunto(&self) -> bool {
        !self.es_texto() && !self.incrustado()
    }

    /// Si es una imagen que se pinta dentro del cuerpo.
    #[must_use]
    pub fn incrustado(&self) -> bool {
        let disposicion_inline = self.disposicion.as_deref() == Some("inline");
        let es_imagen = self.tipo.starts_with("image/");
        disposicion_inline && es_imagen && self.id_contenido.is_some()
            || (self.disposicion.is_none() && es_imagen && self.id_contenido.is_some())
    }

    /// El nombre que se enseñará, con una reserva si el mensaje no trae ninguno.
    #[must_use]
    pub fn nombre_o(&self, reserva: &str) -> String {
        self.nombre.clone().unwrap_or_else(|| reserva.to_owned())
    }
}

/// Un mensaje analizado: sus cabeceras de nivel superior y sus partes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Analizado {
    /// Las cabeceras del mensaje.
    pub cabeceras: Cabeceras,
    /// Las partes, en el orden en que aparecen.
    pub partes: Vec<Parte>,
}

impl Analizado {
    /// El texto del mensaje: prefiere `text/plain`; si no hay, saca el texto del HTML.
    #[must_use]
    pub fn texto(&self) -> Option<String> {
        if let Some(parte) = self.partes.iter().find(|parte| parte.tipo == "text/plain") {
            return Some(decodificar_texto(parte));
        }
        self.partes
            .iter()
            .find(|parte| parte.tipo == "text/html")
            .map(|parte| {
                campus_core::html::html_to_text(
                    Some(&decodificar_texto(parte)),
                    campus_core::html::LIMITE_POR_DEFECTO,
                )
            })
    }

    /// El HTML del mensaje, si lo trae.
    #[must_use]
    pub fn html(&self) -> Option<String> {
        self.partes
            .iter()
            .find(|parte| parte.tipo == "text/html")
            .map(decodificar_texto)
    }

    /// Los adjuntos, con la firma marcada aparte.
    #[must_use]
    pub fn adjuntos(&self) -> Vec<&Parte> {
        self.partes
            .iter()
            .filter(|parte| parte.es_adjunto())
            .collect()
    }
}

/// Analiza un mensaje RFC 5322 completo.
#[must_use]
pub fn analizar(crudo: &[u8]) -> Analizado {
    let (cabeceras, cuerpo) = separar(crudo);
    let mut partes = Vec::new();
    repartir(&cabeceras, cuerpo, 0, &mut partes);
    Analizado { cabeceras, partes }
}

fn separar(crudo: &[u8]) -> (Cabeceras, &[u8]) {
    let (cabecera, cuerpo) = match buscar_doble_salto(crudo) {
        Some((corte, longitud)) => (&crudo[..corte], &crudo[corte + longitud..]),
        None => (crudo, &crudo[crudo.len()..]),
    };
    (leer_cabeceras(cabecera), cuerpo)
}

fn buscar_doble_salto(datos: &[u8]) -> Option<(usize, usize)> {
    let mut indice = 0;
    while indice < datos.len() {
        if datos[indice..].starts_with(b"\r\n\r\n") {
            return Some((indice, 4));
        }
        if datos[indice..].starts_with(b"\n\n") {
            return Some((indice, 2));
        }
        indice += 1;
    }
    None
}

/// Lee cabeceras de un texto, como las devuelve un `FETCH ... HEADER.FIELDS`.
#[must_use]
pub fn leer_cabeceras_de_texto(texto: &str) -> Cabeceras {
    leer_cabeceras(texto.as_bytes())
}

fn leer_cabeceras(crudo: &[u8]) -> Cabeceras {
    let texto = String::from_utf8_lossy(crudo);
    let mut valores: Vec<(String, String)> = Vec::new();
    for linea in texto.lines() {
        if linea.starts_with(' ') || linea.starts_with('\t') {
            // Continuación de la cabecera anterior.
            if let Some((_, valor)) = valores.last_mut() {
                valor.push(' ');
                valor.push_str(linea.trim());
            }
            continue;
        }
        let Some((nombre, valor)) = linea.split_once(':') else {
            continue;
        };
        let nombre = nombre.trim().to_ascii_lowercase();
        if nombre.is_empty() || nombre.contains(' ') {
            continue;
        }
        valores.push((nombre, valor.trim().to_owned()));
    }
    Cabeceras { valores }
}

/// Reparte el cuerpo en partes según el `Content-Type` de sus cabeceras.
fn repartir(cabeceras: &Cabeceras, cuerpo: &[u8], profundidad: usize, partes: &mut Vec<Parte>) {
    let tipo_crudo = cabeceras.obtener("content-type").unwrap_or("text/plain");
    let (tipo, parametros) = tipo_de(tipo_crudo);
    let disposicion_cruda = cabeceras.obtener("content-disposition");
    let (disposicion, parametros_disposicion) = match disposicion_cruda {
        Some(valor) => {
            let (clase, parametros) = tipo_de(valor);
            (Some(clase), parametros)
        }
        None => (None, Vec::new()),
    };

    if tipo.starts_with("multipart/") {
        let frontera = parametros
            .iter()
            .find(|(clave, _)| clave == "boundary")
            .map(|(_, valor)| valor.clone());
        let Some(frontera) = frontera else {
            return;
        };
        if profundidad >= MAX_PROFUNDIDAD {
            return;
        }
        for trozo in trocear_multipart(cuerpo, &frontera) {
            let (sub_cabeceras, sub_cuerpo) = separar(trozo);
            repartir(&sub_cabeceras, sub_cuerpo, profundidad + 1, partes);
        }
        return;
    }

    let contenido = decodificar_cuerpo(
        cabeceras
            .obtener("content-transfer-encoding")
            .unwrap_or("7bit"),
        cuerpo,
    );
    let nombre = parametros_disposicion
        .iter()
        .chain(parametros.iter())
        .find(|(clave, _)| clave == "filename" || clave == "name" || clave == "filename*")
        .map(|(_, valor)| decodificar_nombre(valor));
    let id_contenido = cabeceras
        .obtener("content-id")
        .map(|valor| valor.trim().trim_matches(['<', '>']).to_owned())
        .filter(|valor| !valor.is_empty());
    let charset = parametros
        .iter()
        .find(|(clave, _)| clave == "charset")
        .map(|(_, valor)| valor.to_ascii_lowercase());
    partes.push(Parte {
        tipo,
        disposicion,
        nombre,
        charset,
        id_contenido,
        contenido,
    });
}

fn tipo_de(valor: &str) -> (String, Vec<(String, String)>) {
    let mut trozos = valor.split(';');
    let tipo = trozos
        .next()
        .unwrap_or("text/plain")
        .trim()
        .to_ascii_lowercase();
    let mut parametros = Vec::new();
    for trozo in trozos {
        if let Some((clave, valor)) = trozo.split_once('=') {
            parametros.push((
                clave.trim().to_ascii_lowercase(),
                valor.trim().trim_matches('"').to_owned(),
            ));
        }
    }
    (tipo, parametros)
}

fn trocear_multipart<'a>(cuerpo: &'a [u8], frontera: &str) -> Vec<&'a [u8]> {
    let marca = format!("--{frontera}");
    let marca = marca.as_bytes();
    let mut trozos = Vec::new();
    let mut inicio = None;
    let mut indice = 0;
    while indice + marca.len() <= cuerpo.len() {
        if &cuerpo[indice..indice + marca.len()] == marca {
            if let Some(desde) = inicio {
                let mut fin = indice;
                // El salto de línea que precede a la frontera no es contenido.
                if fin > desde && cuerpo[fin - 1] == b'\n' {
                    fin -= 1;
                }
                if fin > desde && cuerpo[fin - 1] == b'\r' {
                    fin -= 1;
                }
                trozos.push(&cuerpo[desde..fin]);
            }
            // Saltar la línea de la frontera entera.
            let mut siguiente = indice;
            while siguiente < cuerpo.len() && cuerpo[siguiente] != b'\n' {
                siguiente += 1;
            }
            siguiente = (siguiente + 1).min(cuerpo.len());
            // `--` al final cierra el multipart.
            let resto = &cuerpo[indice..siguiente];
            if resto.starts_with(b"--") && resto.get(marca.len()..marca.len() + 2) == Some(b"--") {
                inicio = None;
                break;
            }
            inicio = Some(siguiente);
            indice = siguiente;
            continue;
        }
        indice += 1;
    }
    if let Some(desde) = inicio
        && desde < cuerpo.len()
    {
        trozos.push(&cuerpo[desde..]);
    }
    trozos
}

fn decodificar_cuerpo(codificacion: &str, cuerpo: &[u8]) -> Vec<u8> {
    match codificacion.trim().to_ascii_lowercase().as_str() {
        "base64" => {
            let texto = String::from_utf8_lossy(cuerpo);
            base64_decodificar(&texto).unwrap_or_else(|_| cuerpo.to_vec())
        }
        "quoted-printable" => {
            let texto = String::from_utf8_lossy(cuerpo);
            quoted_printable_decodificar(&texto)
        }
        _ => cuerpo.to_vec(),
    }
}

fn decodificar_nombre(valor: &str) -> String {
    // `filename*=UTF-8''acta%20de%20la%20reuni%C3%B3n.pdf`
    if let Some((_, resto)) = valor.split_once("''") {
        return decodificar_porcentaje(resto);
    }
    decodificar_palabras(valor)
}

fn decodificar_porcentaje(valor: &str) -> String {
    let bytes = valor.as_bytes();
    let mut salida = Vec::with_capacity(bytes.len());
    let mut indice = 0;
    while indice < bytes.len() {
        match bytes[indice] {
            b'%' if indice + 2 < bytes.len() => {
                let alto = (bytes[indice + 1] as char).to_digit(16);
                let bajo = (bytes[indice + 2] as char).to_digit(16);
                if let (Some(alto), Some(bajo)) = (alto, bajo) {
                    salida.push(u8::try_from(alto * 16 + bajo).unwrap_or(b'?'));
                    indice += 3;
                } else {
                    salida.push(bytes[indice]);
                    indice += 1;
                }
            }
            byte => {
                salida.push(byte);
                indice += 1;
            }
        }
    }
    String::from_utf8_lossy(&salida).into_owned()
}

fn decodificar_texto(parte: &Parte) -> String {
    match parte.charset.as_deref().unwrap_or("utf-8") {
        "iso-8859-1" | "latin1" | "latin-1" | "windows-1252" | "cp1252" => parte
            .contenido
            .iter()
            .map(|byte| char::from(*byte))
            .collect(),
        _ => String::from_utf8_lossy(&parte.contenido).into_owned(),
    }
}

/// Las cabeceras que se enseñan de un mensaje, ya decodificadas, para no exponer el analizador.
#[must_use]
pub fn cabeceras_visibles(cabeceras: &Cabeceras) -> BTreeMap<String, String> {
    let mut mapa = BTreeMap::new();
    for nombre in ["from", "to", "subject", "date", "message-id", "references"] {
        if let Some(valor) = cabeceras.obtener(nombre) {
            mapa.insert(nombre.to_owned(), decodificar_palabras(valor));
        }
    }
    mapa
}

#[cfg(test)]
mod pruebas {
    use super::*;

    const MULTIPARTE: &str = concat!(
        "From: Coordinación <coordinacion@usc.test>\r\n",
        "To: alumno@usc.test\r\n",
        "Subject: =?utf-8?B?QWN0YSBkZSBsYSByZXVuacOzbg==?=\r\n",
        "Message-ID: <4f2a9c1e77@usc.test>\r\n",
        "Date: Tue, 3 Feb 2026 09:15:00 +0100\r\n",
        "MIME-Version: 1.0\r\n",
        "Content-Type: multipart/mixed; boundary=\"corte\"\r\n",
        "\r\n",
        "--corte\r\n",
        "Content-Type: multipart/alternative; boundary=\"alternativa\"\r\n",
        "\r\n",
        "--alternativa\r\n",
        "Content-Type: text/plain; charset=utf-8\r\n",
        "Content-Transfer-Encoding: quoted-printable\r\n",
        "\r\n",
        "Adjunto el acta de la reuni=C3=B3n.\r\n",
        "--alternativa\r\n",
        "Content-Type: text/html; charset=utf-8\r\n",
        "\r\n",
        "<p>Adjunto el acta.</p>\r\n",
        "--alternativa--\r\n",
        "--corte\r\n",
        "Content-Type: application/pdf; name=\"acta.pdf\"\r\n",
        "Content-Disposition: attachment; filename=\"acta.pdf\"\r\n",
        "Content-Transfer-Encoding: base64\r\n",
        "\r\n",
        "JVBERi0xLjQgZXNpbnRldGljbw==\r\n",
        "--corte\r\n",
        "Content-Type: image/png; name=\"firma.png\"\r\n",
        "Content-Disposition: inline; filename=\"firma.png\"\r\n",
        "Content-ID: <firma@usc.test>\r\n",
        "Content-Transfer-Encoding: base64\r\n",
        "\r\n",
        "iVBORw0KGgo=\r\n",
        "--corte--\r\n",
    );

    #[test]
    fn el_mensaje_se_reparte_en_texto_adjunto_y_firma() {
        let analizado = analizar(MULTIPARTE.as_bytes());
        assert_eq!(analizado.cabeceras.cuantas(), 7);
        assert_eq!(
            analizado.cabeceras.obtener("subject"),
            Some("=?utf-8?B?QWN0YSBkZSBsYSByZXVuacOzbg==?=")
        );
        assert_eq!(
            analizado.texto().as_deref(),
            Some("Adjunto el acta de la reunión.")
        );
        assert_eq!(analizado.html().as_deref(), Some("<p>Adjunto el acta.</p>"));
        let adjuntos = analizado.adjuntos();
        assert_eq!(adjuntos.len(), 1, "la firma no es un adjunto");
        assert_eq!(adjuntos[0].nombre.as_deref(), Some("acta.pdf"));
        assert_eq!(adjuntos[0].contenido, b"%PDF-1.4 esintetico");
        let firmas: Vec<&Parte> = analizado
            .partes
            .iter()
            .filter(|parte| parte.incrustado())
            .collect();
        assert_eq!(firmas.len(), 1);
        assert_eq!(firmas[0].id_contenido.as_deref(), Some("firma@usc.test"));
    }

    #[test]
    fn las_cabeceras_se_despliegan_y_las_visibles_se_decodifican() {
        let crudo = concat!(
            "Subject: =?utf-8?B?QWN0YQ==?=\r\n",
            "\tde la reunión\r\n",
            "From: a@usc.test\r\n",
            "\r\n",
            "hola\r\n"
        );
        let analizado = analizar(crudo.as_bytes());
        assert_eq!(
            analizado.cabeceras.obtener("subject"),
            Some("=?utf-8?B?QWN0YQ==?= de la reunión")
        );
        let visibles = cabeceras_visibles(&analizado.cabeceras);
        assert_eq!(visibles["subject"], "Acta de la reunión");
        assert_eq!(analizado.texto().as_deref(), Some("hola\r\n"));
    }

    #[test]
    fn un_mensaje_sin_multipart_tambien_se_lee() {
        let cabeceras = "Content-Type: text/plain; charset=iso-8859-1\r\nContent-Transfer-Encoding: 8bit\r\n\r\n";
        let mut crudo = cabeceras.as_bytes().to_vec();
        // `reunión` en ISO-8859-1: la ó es un solo byte, que no es UTF-8 válido.
        crudo.extend_from_slice(b"reuni\xf3n\r\n");
        let analizado = analizar(&crudo);
        assert_eq!(analizado.texto().as_deref(), Some("reunión\r\n"));
    }

    #[test]
    fn un_nombre_con_filename_estrella_se_decodifica() {
        assert_eq!(
            decodificar_nombre("UTF-8''acta%20de%20la%20reuni%C3%B3n.pdf"),
            "acta de la reunión.pdf"
        );
        assert_eq!(decodificar_nombre("=?utf-8?B?YWN0YS5wZGY=?="), "acta.pdf");
    }
}
