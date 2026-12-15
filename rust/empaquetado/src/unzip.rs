//! Lector de `.zip` mínimo: el método «stored» y nada más.
//!
//! El paquete `.mcpb` se escribe con `zip.rs`, que no comprime. Para comprobar lo que se ha escrito
//! —que `manifest.json` está en la raíz, que el binario lleva su modo y sus bytes, que no se ha
//! colado nada— basta con leer ese mismo subconjunto del formato, sin traer una dependencia de
//! descompresión: este crate no tiene ninguna y no la va a ganar para leer su propio paquete.
//!
//! Lo que no se perdona es que el archivo no cuadre. Si el método no es «stored», si el directorio
//! central no ocupa lo que dice, si una entrada se sale del archivo o si el CRC de sus bytes no es
//! el que declara, se dice qué entrada es y qué se esperaba. Un lector que se salta eso acepta un
//! paquete roto y lo llama bueno.

use crate::crc32::crc32;

const FIRMA_LOCAL: u32 = 0x0403_4b50;
const FIRMA_CENTRAL: u32 = 0x0201_4b50;
const FIRMA_FIN: u32 = 0x0605_4b50;

/// La cabecera local sin el nombre ni el campo extra: firma(4), versión(2), banderas(2), método(2),
/// hora(2), fecha(2), crc(4), comprimido(4), sin_comprimir(4), largo del nombre(2), largo del
/// extra(2).
const LOCAL_FIJA: usize = 30;
/// La entrada del directorio central sin nombre, extra ni comentario.
const CENTRAL_FIJA: usize = 46;
/// El fin del directorio central sin comentario.
const FIN_FIJO: usize = 22;
/// El comentario del fin del directorio central puede llegar a 65 535 bytes.
const COMENTARIO_MAXIMO: usize = 65_535;
/// El método «stored»: los bytes van tal cual, sin comprimir.
const METODO_STORED: u16 = 0;

/// Una entrada del archivo, ya leída: nombre, permisos y bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entrada {
    /// El nombre tal y como está escrito, con `/` y sin carpeta por delante.
    pub nombre: String,
    /// Los permisos POSIX de la mitad alta de los atributos externos (`0o755`, `0o644`).
    pub modo: u32,
    /// El contenido, tal cual: el archivo no comprime.
    pub contenido: Vec<u8>,
}

impl Entrada {
    /// Si el modo lleva algún bit de ejecución.
    #[must_use]
    pub(crate) fn ejecutable(&self) -> bool {
        self.modo & 0o111 != 0
    }
}

/// Una entrada del directorio central: lo que hace falta para ir a buscar sus bytes.
#[derive(Debug)]
struct Registro {
    nombre: String,
    crc: u32,
    tamano: u32,
    modo: u32,
    inicio_local: usize,
}

/// Lee todas las entradas de un `.zip` sin comprimir.
///
/// # Errors
///
/// Si el archivo no es un `.zip`, si está cortado, si una entrada usa otro método que «stored», si
/// el directorio central no cuadra con lo que declara o si el CRC de una entrada no coincide con
/// sus bytes. El mensaje dice qué entrada y qué se esperaba.
pub(crate) fn leer(datos: &[u8]) -> Result<Vec<Entrada>, String> {
    let (cuantas, inicio, tamano) = fin_del_directorio(datos)?;
    let fin = inicio.checked_add(tamano).ok_or_else(|| {
        format!("el directorio central dice {tamano} bytes desde {inicio}: no cabe en el archivo")
    })?;
    if fin > datos.len() {
        return Err(format!(
            "el directorio central dice {tamano} bytes desde {inicio} y el archivo tiene {}: no \
             cuadra",
            datos.len()
        ));
    }
    let mut cursor = inicio;
    let mut registros = Vec::with_capacity(cuantas);
    for _ in 0..cuantas {
        registros.push(leer_central(datos, &mut cursor)?);
    }
    if cursor != fin {
        return Err(format!(
            "el directorio central dice {tamano} bytes y ocupa {}: no cuadra",
            cursor - inicio
        ));
    }
    let mut entradas = Vec::with_capacity(registros.len());
    for registro in registros {
        entradas.push(leer_local(datos, &registro)?);
    }
    Ok(entradas)
}

/// Dónde empieza y cuánto ocupa el directorio central, y cuántas entradas declara.
///
/// Se busca el fin del directorio central desde el final, que es como se lee un `.zip` sin conocer
/// su estructura: la firma puede aparecer dentro de un comentario, así que solo vale la que deja el
/// comentario que declara justo al final del archivo.
fn fin_del_directorio(datos: &[u8]) -> Result<(usize, usize, usize), String> {
    if datos.len() < FIN_FIJO {
        return Err(format!(
            "{} bytes no son un .zip: no llegan ni a la cabecera del final",
            datos.len()
        ));
    }
    let desde = datos.len().saturating_sub(FIN_FIJO + COMENTARIO_MAXIMO);
    for posicion in (desde..=datos.len() - FIN_FIJO).rev() {
        if u32_en(datos, posicion)? != FIRMA_FIN {
            continue;
        }
        let comentario = usize::from(u16_en(datos, posicion + 20)?);
        if posicion + FIN_FIJO + comentario != datos.len() {
            continue;
        }
        let cuantas = usize::from(u16_en(datos, posicion + 10)?);
        let tamano = usize::try_from(u32_en(datos, posicion + 12)?).unwrap_or(usize::MAX);
        let inicio = usize::try_from(u32_en(datos, posicion + 16)?).unwrap_or(usize::MAX);
        return Ok((cuantas, inicio, tamano));
    }
    Err(
        "no se encontró el final del directorio central: el archivo no es un .zip o está cortado"
            .to_owned(),
    )
}

/// Una entrada del directorio central, y el cursor detrás de ella.
fn leer_central(datos: &[u8], cursor: &mut usize) -> Result<Registro, String> {
    let inicio = *cursor;
    if u32_en(datos, inicio)? != FIRMA_CENTRAL {
        return Err(format!(
            "en {inicio} no empieza una entrada del directorio central: el directorio central no \
             cuadra"
        ));
    }
    let metodo = u16_en(datos, inicio + 10)?;
    let crc = u32_en(datos, inicio + 16)?;
    let comprimido = u32_en(datos, inicio + 20)?;
    let sin_comprimir = u32_en(datos, inicio + 24)?;
    let nombre_largo = usize::from(u16_en(datos, inicio + 28)?);
    let extra_largo = usize::from(u16_en(datos, inicio + 30)?);
    let comentario_largo = usize::from(u16_en(datos, inicio + 32)?);
    let externos = u32_en(datos, inicio + 38)?;
    let inicio_local = usize::try_from(u32_en(datos, inicio + 42)?).unwrap_or(usize::MAX);
    let desde = inicio + CENTRAL_FIJA;
    let hasta = desde.checked_add(nombre_largo).ok_or_else(|| {
        format!(
            "una entrada del directorio central dice un nombre de {nombre_largo} bytes: no cabe"
        )
    })?;
    let bytes = datos.get(desde..hasta).ok_or_else(|| {
        format!(
            "el nombre de la entrada del directorio central que empieza en {inicio} se sale del \
             archivo"
        )
    })?;
    let nombre = String::from_utf8(bytes.to_vec())
        .map_err(|error| format!("el nombre de una entrada no es UTF-8: {error}"))?;
    if metodo != METODO_STORED {
        return Err(format!(
            "«{nombre}» va con el método {metodo}: este lector solo abre «stored» (0), sin \
             compresión"
        ));
    }
    if comprimido != sin_comprimir {
        return Err(format!(
            "«{nombre}» dice {comprimido} bytes comprimidos y {sin_comprimir} sin comprimir: sin \
             compresión tienen que ser los mismos"
        ));
    }
    *cursor = hasta
        .checked_add(extra_largo)
        .and_then(|posicion| posicion.checked_add(comentario_largo))
        .ok_or_else(|| {
            "una entrada del directorio central dice un tamaño imposible: no cuadra".to_owned()
        })?;
    Ok(Registro {
        nombre,
        crc,
        tamano: sin_comprimir,
        // La mitad alta de los atributos externos es el modo POSIX; el resto, el tipo de fichero.
        modo: (externos >> 16) & 0o777,
        inicio_local,
    })
}

/// Los bytes de una entrada, comprobando su cabecera local y su CRC.
fn leer_local(datos: &[u8], registro: &Registro) -> Result<Entrada, String> {
    let inicio = registro.inicio_local;
    if u32_en(datos, inicio)? != FIRMA_LOCAL {
        return Err(format!(
            "«{}» dice empezar en {inicio} y ahí no hay una cabecera local: el archivo no cuadra",
            registro.nombre
        ));
    }
    let nombre_largo = usize::from(u16_en(datos, inicio + 26)?);
    let extra_largo = usize::from(u16_en(datos, inicio + 28)?);
    let desde = inicio + LOCAL_FIJA + nombre_largo + extra_largo;
    let hasta = desde
        .checked_add(usize::try_from(registro.tamano).unwrap_or(usize::MAX))
        .ok_or_else(|| format!("«{}» dice un tamaño imposible", registro.nombre))?;
    let contenido = datos.get(desde..hasta).ok_or_else(|| {
        format!(
            "el contenido de «{}» se sale del archivo: dice {} bytes desde {desde} y el archivo \
             tiene {}",
            registro.nombre,
            registro.tamano,
            datos.len()
        )
    })?;
    let real = crc32(contenido);
    if real != registro.crc {
        return Err(format!(
            "«{}» declara CRC {:08x} y sus bytes dan {real:08x}: el contenido no es el que se \
             empaquetó",
            registro.nombre, registro.crc
        ));
    }
    Ok(Entrada {
        nombre: registro.nombre.clone(),
        modo: registro.modo,
        contenido: contenido.to_vec(),
    })
}

/// Dos bytes en little endian, o qué falta.
fn u16_en(datos: &[u8], posicion: usize) -> Result<u16, String> {
    let trozo = datos
        .get(posicion..posicion.saturating_add(2))
        .ok_or_else(|| {
            format!(
                "el archivo tiene {} bytes y se pidieron 2 en {posicion}",
                datos.len()
            )
        })?;
    Ok(u16::from_le_bytes([trozo[0], trozo[1]]))
}

/// Cuatro bytes en little endian, o qué falta.
fn u32_en(datos: &[u8], posicion: usize) -> Result<u32, String> {
    let trozo = datos
        .get(posicion..posicion.saturating_add(4))
        .ok_or_else(|| {
            format!(
                "el archivo tiene {} bytes y se pidieron 4 en {posicion}",
                datos.len()
            )
        })?;
    Ok(u32::from_le_bytes([trozo[0], trozo[1], trozo[2], trozo[3]]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archivo::Entrada as EntradaDelArchivo;

    fn entradas() -> Vec<EntradaDelArchivo<'static>> {
        vec![
            EntradaDelArchivo {
                nombre: "manifest.json",
                modo: 0o644,
                contenido: b"{\"manifest_version\":\"0.4\"}",
            },
            EntradaDelArchivo {
                nombre: "server/bin/campus-usc-mcp",
                modo: 0o755,
                contenido: b"binario falso",
            },
        ]
    }

    fn datos() -> Vec<u8> {
        crate::zip::escribir(&entradas(), 1_765_000_000).expect("zip")
    }

    /// La posición del directorio central tal y como lo escribe `zip.rs`: empieza por su firma.
    fn inicio_central(datos: &[u8]) -> usize {
        datos
            .windows(4)
            .position(|ventana| ventana == FIRMA_CENTRAL.to_le_bytes())
            .expect("directorio central")
    }

    // Lo que escribe `zip.rs` se vuelve a leer igual: nombres, modos y bytes.
    #[test]
    fn abre_lo_que_escribe_el_escritor() {
        let leidas = leer(&datos()).expect("se tiene que poder leer");
        assert_eq!(leidas.len(), 2);
        assert_eq!(leidas[0].nombre, "manifest.json");
        assert_eq!(leidas[0].modo, 0o644);
        assert_eq!(leidas[0].contenido, b"{\"manifest_version\":\"0.4\"}");
        assert!(!leidas[0].ejecutable());
        assert_eq!(leidas[1].nombre, "server/bin/campus-usc-mcp");
        assert_eq!(leidas[1].modo, 0o755);
        assert_eq!(leidas[1].contenido, b"binario falso");
        assert!(leidas[1].ejecutable());
    }

    #[test]
    fn un_archivo_sin_entradas_se_lee_vacio() {
        let vacio = crate::zip::escribir(&[], 1_765_000_000).expect("zip vacío");
        assert_eq!(leer(&vacio).expect("se lee"), Vec::<Entrada>::new());
    }

    // Sin compresión declarada no hay nada que descomprimir: se dice antes de leer bytes que no se
    // entienden, en vez de devolver contenido basura.
    #[test]
    fn otro_metodo_es_un_error_que_lo_dice() {
        let mut datos = datos();
        let central = inicio_central(&datos);
        datos[8..10].copy_from_slice(&8_u16.to_le_bytes()); // cabecera local: deflate
        datos[central + 10..central + 12].copy_from_slice(&8_u16.to_le_bytes()); // central
        let error = leer(&datos).expect_err("deflate no se admite");
        assert!(error.contains("stored"), "{error}");
        assert!(error.contains("manifest.json"), "{error}");
    }

    #[test]
    fn un_archivo_cortado_es_un_error_que_lo_dice() {
        let mut datos = datos();
        datos.truncate(datos.len() - 5);
        let error = leer(&datos).expect_err("cortado");
        assert!(
            error.contains(".zip") && error.contains("cortado"),
            "{error}"
        );
        assert!(leer(b"no soy un zip").is_err());
    }

    #[test]
    fn un_directorio_central_que_no_cuadra_es_un_error() {
        let mut datos = datos();
        let fin = datos.len() - FIN_FIJO;
        // El inicio del directorio central apuntado a donde no hay una entrada suya.
        datos[fin + 16..fin + 20].copy_from_slice(&0_u32.to_le_bytes());
        let error = leer(&datos).expect_err("no cuadra");
        assert!(error.contains("no cuadra"), "{error}");
    }

    #[test]
    fn unos_bytes_que_no_son_los_que_declara_el_crc_son_un_error() {
        let mut datos = datos();
        let posicion = datos
            .windows(b"binario falso".len())
            .position(|ventana| ventana == b"binario falso")
            .expect("el contenido");
        datos[posicion] = b'B';
        let error = leer(&datos).expect_err("el CRC no cuadra");
        assert!(error.contains("CRC"), "{error}");
        assert!(error.contains("server/bin/campus-usc-mcp"), "{error}");
    }

    #[test]
    fn los_modos_viajan_en_los_atributos_externos() {
        let entradas = [
            EntradaDelArchivo {
                nombre: "a",
                modo: 0o755,
                contenido: b"a",
            },
            EntradaDelArchivo {
                nombre: "b",
                modo: 0o600,
                contenido: b"b",
            },
        ];
        let leidas =
            leer(&crate::zip::escribir(&entradas, 1_765_000_000).expect("zip")).expect("se lee");
        assert_eq!(leidas[0].modo, 0o755);
        assert_eq!(leidas[1].modo, 0o600);
        assert!(!leidas[1].ejecutable());
    }
}
