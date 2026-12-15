//! El canal sintético y la política: lo que rechaza, lo que entrega en trozos y lo que dice al fallar.
//!
//! Estas pruebas son del **contrato**, no de una biblioteca TLS: [`TlsSintetico`] no hace
//! criptografía y no puede hablar con ningún servidor, y por eso lo que se comprueba es que se niega
//! exactamente a lo que un canal real tendría que negarse (un nombre que no es el suyo, una versión
//! por debajo del mínimo, un ALPN que no habla, un trozo por encima del tope) y que entrega el guion
//! en trozos que no pasan de [`TROZO_MAXIMO`].
//!
//! Un canal sintético que pasara estas pruebas no dice nada de un servidor real. Lo que sí dice es
//! que el contrato no se puede cumplir a medias.

use campus_transporte::tls::{
    Destino, ErrorTls, PoliticaTls, SesionTls, TROZO_MAXIMO, TlsBloqueado, TlsSintetico, Version,
};

/// El servidor de los guiones: el dominio reservado `.test`, que no existe ni se resuelve.
const SERVIDOR: &str = "outlook.usc.test";

fn canal_con_guion() -> TlsSintetico {
    TlsSintetico::con_guion(SERVIDOR, vec!["* OK IMAP listo\r\n".to_owned()])
}

fn destino() -> Destino {
    match Destino::imap(SERVIDOR) {
        Ok(destino) => destino,
        Err(fallo) => panic!("el destino de las pruebas tiene que valer: {fallo}"),
    }
}

#[test]
fn un_nombre_que_no_es_el_del_servidor_no_abre_canal() {
    let mut canal = canal_con_guion();
    let otro = Destino::imap("imap.otro.test");
    let error = match otro {
        Ok(otro) => canal.saludar(&otro, &PoliticaTls::por_defecto()),
        Err(fallo) => panic!("el destino de la prueba tiene que valer: {fallo}"),
    };
    assert_eq!(
        error,
        Err(ErrorTls::NombreNoCoincide {
            esperado: SERVIDOR.to_owned()
        })
    );
    // Y el motivo dice cuál era el nombre del certificado, no solo que no cuadra.
    if let Err(fallo) = error {
        assert_eq!(fallo.como_texto(), "el nombre no coincide");
        assert!(fallo.to_string().contains(SERVIDOR), "{fallo}");
    }
}

#[test]
fn una_negociacion_por_debajo_del_minimo_se_rechaza() {
    // El guion alcanza TLS 1.2 (lo que hace un servidor viejo) y la política exige 1.3.
    let mut canal = canal_con_guion();
    let exigente = PoliticaTls::por_defecto().con_version_minima(Version::Tls13);
    assert_eq!(
        canal.saludar(&destino(), &exigente),
        Err(ErrorTls::VersionInsuficiente {
            negociada: Version::Tls12
        })
    );
    // Con el mínimo del contrato sí entra, y dice qué versión se acordó.
    match canal.saludar(&destino(), &PoliticaTls::por_defecto()) {
        Ok(negociacion) => {
            assert_eq!(negociacion.version, Version::Tls12);
            assert!(negociacion.certificado_verificado());
        }
        Err(fallo) => panic!("con TLS 1.2 como mínimo tendría que entrar: {fallo}"),
    }
    // Y un canal que alcanza 1.3 pasa el mínimo de 1.3.
    let mut moderno = canal_con_guion().con_version(Version::Tls13);
    match moderno.saludar(&destino(), &exigente) {
        Ok(negociacion) => assert_eq!(negociacion.version, Version::Tls13),
        Err(fallo) => panic!("un canal de TLS 1.3 tendría que pasar: {fallo}"),
    }
}

#[test]
fn un_alpn_que_el_servidor_no_habla_no_se_acuerda() {
    let mut canal = canal_con_guion();
    let politica = PoliticaTls::por_defecto().con_alpn("imap");
    assert_eq!(
        canal.saludar(&destino(), &politica),
        Err(ErrorTls::AlpnNoAcordado {
            esperado: "imap".to_owned()
        })
    );
    // Si el servidor del guion lo habla, se acuerda y se devuelve.
    let mut hablador = canal_con_guion().acepta_alpn("imap");
    match hablador.saludar(&destino(), &politica) {
        Ok(negociacion) => assert_eq!(negociacion.alpn.as_deref(), Some("imap")),
        Err(fallo) => panic!("el canal habla imap y tendría que acordarlo: {fallo}"),
    }
    // Y sin pedir ALPN, no se acuerda ninguno: por defecto no se pide nada.
    let mut mudo = canal_con_guion();
    match mudo.saludar(&destino(), &PoliticaTls::por_defecto()) {
        Ok(negociacion) => assert_eq!(negociacion.alpn, None),
        Err(fallo) => panic!("sin ALPN pedido tendría que entrar: {fallo}"),
    }
}

#[test]
fn leer_o_escribir_sin_saludar_es_sesion_no_abierta() {
    let mut canal = canal_con_guion();
    assert_eq!(canal.leer(16), Err(ErrorTls::SesionNoAbierta));
    assert_eq!(
        canal.escribir(b"A1 NOOP\r\n"),
        Err(ErrorTls::SesionNoAbierta)
    );
    assert_eq!(canal.cerrar(), Err(ErrorTls::SesionNoAbierta));
    // Después de cerrar tampoco: el saludo no se hereda.
    match canal.saludar(&destino(), &PoliticaTls::por_defecto()) {
        Ok(_) => {}
        Err(fallo) => panic!("el saludo de las pruebas tendría que entrar: {fallo}"),
    }
    assert_eq!(canal.cerrar(), Ok(()));
    assert_eq!(canal.leer(16), Err(ErrorTls::SesionNoAbierta));
    assert_eq!(
        canal.escribir(b"A1 NOOP\r\n"),
        Err(ErrorTls::SesionNoAbierta)
    );
    // Y cerrar dos veces tampoco: ya no hay sesión que cerrar.
    assert_eq!(canal.cerrar(), Err(ErrorTls::SesionNoAbierta));
}

#[test]
fn un_trozo_mayor_que_el_tope_se_rechaza() {
    let mut canal = canal_con_guion();
    match canal.saludar(&destino(), &PoliticaTls::por_defecto()) {
        Ok(_) => {}
        Err(fallo) => panic!("el saludo de las pruebas tendría que entrar: {fallo}"),
    }
    // El tope es el mismo en las dos direcciones.
    assert_eq!(
        canal.leer(TROZO_MAXIMO + 1),
        Err(ErrorTls::DemasiadoGrande {
            limite: TROZO_MAXIMO
        })
    );
    assert_eq!(
        canal.escribir(&vec![b'x'; TROZO_MAXIMO + 1]),
        Err(ErrorTls::DemasiadoGrande {
            limite: TROZO_MAXIMO
        })
    );
    // Justo en el tope, entra.
    assert_eq!(
        canal.leer(TROZO_MAXIMO),
        Ok(b"* OK IMAP listo\r\n".to_vec())
    );
    assert_eq!(canal.escribir(&vec![b'x'; TROZO_MAXIMO]), Ok(()));
}

#[test]
fn el_guion_se_entrega_en_trozos_que_no_pasan_del_tope() {
    let primero = "a".repeat(TROZO_MAXIMO + 8);
    let segundo = "b".repeat(TROZO_MAXIMO * 2);
    let esperado: Vec<u8> = format!("{primero}{segundo}").into_bytes();
    let mut canal = TlsSintetico::con_guion(SERVIDOR, vec![primero, segundo]);
    match canal.saludar(&destino(), &PoliticaTls::por_defecto()) {
        Ok(_) => {}
        Err(fallo) => panic!("el saludo de las pruebas tendría que entrar: {fallo}"),
    }

    let mut recibido: Vec<u8> = Vec::new();
    let mut trozos = 0_usize;
    loop {
        // Se pide siempre el tope: es lo que hace un lector con un búfer del tamaño del contrato.
        let trozo = match canal.leer(TROZO_MAXIMO) {
            Ok(trozo) => trozo,
            Err(fallo) => panic!("la lectura {trozos} no tendría que fallar: {fallo}"),
        };
        if trozo.is_empty() {
            break;
        }
        assert!(
            trozo.len() <= TROZO_MAXIMO,
            "el trozo {trozos} mide {} bytes y el tope es {TROZO_MAXIMO}",
            trozo.len()
        );
        recibido.extend_from_slice(&trozo);
        trozos += 1;
        assert!(trozos < 1_000, "el guion no se acaba");
    }

    assert_eq!(recibido.len(), esperado.len());
    assert_eq!(recibido, esperado);
    // El guion de este tamaño no cabe en un trozo: si se entrega en uno, algo no trocea.
    assert!(trozos > 1, "se ha entregado todo en {trozos} trozo(s)");
    // El primer trozo es el tope entero: se pide el tope y hay más guion del que cabe.
    let mut otro = TlsSintetico::con_guion(SERVIDOR, vec!["c".repeat(TROZO_MAXIMO + 1)]);
    match otro.saludar(&destino(), &PoliticaTls::por_defecto()) {
        Ok(_) => {}
        Err(fallo) => panic!("el saludo de las pruebas tendría que entrar: {fallo}"),
    }
    assert_eq!(otro.leer(TROZO_MAXIMO).map(|t| t.len()), Ok(TROZO_MAXIMO));
}

#[test]
fn pedir_menos_que_el_tope_devuelve_como_mucho_lo_pedido() {
    let mut canal = TlsSintetico::con_guion(SERVIDOR, vec!["x".repeat(100)]);
    match canal.saludar(&destino(), &PoliticaTls::por_defecto()) {
        Ok(_) => {}
        Err(fallo) => panic!("el saludo de las pruebas tendría que entrar: {fallo}"),
    }
    assert_eq!(canal.leer(10).map(|trozo| trozo.len()), Ok(10));
    assert_eq!(canal.leer(1_000).map(|trozo| trozo.len()), Ok(90));
    assert_eq!(canal.leer(1_000).map(|trozo| trozo.len()), Ok(0));
}

#[test]
fn lo_escrito_queda_en_la_bandeja_del_canal() {
    let mut canal = canal_con_guion();
    match canal.saludar(&destino(), &PoliticaTls::por_defecto()) {
        Ok(_) => {}
        Err(fallo) => panic!("el saludo de las pruebas tendría que entrar: {fallo}"),
    }
    assert_eq!(canal.escribir(b"A1 NOOP\r\n"), Ok(()));
    assert_eq!(canal.escribir(b"A2 LOGOUT\r\n"), Ok(()));
    assert_eq!(canal.escrito(), b"A1 NOOP\r\nA2 LOGOUT\r\n".to_vec());
}

#[test]
fn el_debug_del_canal_sintetico_no_ensena_la_credencial_que_se_escribio() {
    /// La marca del token, para poder buscarla en cualquier texto que se imprima.
    const MARCA: &str = "TOKEN-QUE-NO-DEBE-SALIR-7f3a";

    // La bandeja del doble guarda lo que se le escribe, y lo que se le escribe al autenticarse es la
    // respuesta SASL de XOAUTH2: `user=…`, `auth=Bearer <token>`, separados por `\x01` y en base64.
    // O sea: la credencial. El `Debug` derivado la imprimía.
    let credencial = campus_mail::codificacion::base64_codificar(
        format!("user=alumno@usc.test\x01auth=Bearer {MARCA}\x01\x01").as_bytes(),
    );
    let escrito = format!("a1 AUTHENTICATE XOAUTH2 {credencial}\r\n");
    let mut canal = canal_con_guion();
    match canal.saludar(&destino(), &PoliticaTls::por_defecto()) {
        Ok(_) => {}
        Err(fallo) => panic!("el saludo de las pruebas tendría que entrar: {fallo}"),
    }
    assert_eq!(canal.escribir(escrito.as_bytes()), Ok(()));

    let texto = format!("{canal:?}");
    assert!(!texto.contains(MARCA), "el token en claro: {texto}");
    assert!(
        !texto.contains(&credencial),
        "la credencial en base64: {texto}"
    );
    // Y tampoco la bandeja volcada como lista de bytes, que es la forma que tomaba el `Debug` del
    // `Vec<u8>`: buscar la marca no bastaría para detectarlo.
    assert!(
        !texto.contains(format!("{:?}", escrito.as_bytes()).as_str()),
        "la bandeja entera: {texto}"
    );
    // Lo que sí se imprime es cuánto ocupa, que sirve para depurar sin filtrar nada.
    assert!(texto.contains("bandeja_bytes"), "{texto}");
    assert!(texto.contains(&escrito.len().to_string()), "{texto}");
}

#[test]
fn un_destino_invalido_se_rechaza_con_su_motivo() {
    let demasiado_largo = "a".repeat(300);
    let casos = [
        ("", "vacío"),
        ("imaps://outlook.office365.com", "esquema"),
        ("outlook.office365.com:993", "dos puntos"),
        ("127.0.0.1", "IP"),
        ("[::1]", "dos puntos"),
        ("outlook office365.com", "espacios"),
        ("buzón.test", "ASCII"),
        (demasiado_largo.as_str(), "253"),
    ];
    for (bruto, esperado) in casos {
        match Destino::graph(bruto) {
            Ok(destino) => panic!("«{bruto}» no debería valer: {destino:?}"),
            Err(ErrorTls::DestinoInvalido { motivo }) => {
                assert!(
                    motivo.contains(esperado),
                    "«{bruto}» debería decir «{esperado}», dice «{motivo}»"
                );
            }
            Err(otro) => panic!("«{bruto}» debería ser un destino inválido, es {otro:?}"),
        }
    }
    // Y el puerto no se puede colar por el nombre: lo pone la vía.
    assert_eq!(
        Destino::imap(SERVIDOR).as_ref().map(Destino::puerto),
        Ok(993)
    );
    assert_eq!(
        Destino::graph("graph.usc.test")
            .as_ref()
            .map(Destino::puerto),
        Ok(443)
    );
}

#[test]
fn el_canal_bloqueado_dice_su_motivo_y_no_finge() {
    let mut bloqueado = TlsBloqueado::nuevo("no hay una biblioteca TLS auditada en este árbol");
    assert_eq!(
        bloqueado.saludar(&destino(), &PoliticaTls::por_defecto()),
        Err(ErrorTls::NoImplementado(
            "no hay una biblioteca TLS auditada en este árbol"
        ))
    );
    // Y no hay truco que lo abra: todas las operaciones dicen lo mismo.
    for resultado in [bloqueado.escribir(b"x"), bloqueado.cerrar()] {
        assert_eq!(
            resultado,
            Err(ErrorTls::NoImplementado(
                "no hay una biblioteca TLS auditada en este árbol"
            ))
        );
    }
    assert_eq!(
        bloqueado.leer(16),
        Err(ErrorTls::NoImplementado(
            "no hay una biblioteca TLS auditada en este árbol"
        ))
    );
}
