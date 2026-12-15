//! La ventana: pinta la vista y recoge lo que la persona hace.
//!
//! Nada de lo que hay aquí decide un estado, un texto ni un permiso: eso está en
//! [`campus_ui_state`] y se prueba allí. Esta crate traduce teclas a acciones, pinta la vista con
//! los colores del tema y pide las órdenes al [`Motor`].
//!
//! El foco es de egui y el orden es de la vista: se pintan los botones en el orden del contrato y
//! egui los recorre con Tab en ese mismo orden. Enter y Espacio activan el que tenga el foco;
//! Escape cierra el aviso o el fallo que esté abierto, nunca la ventana.

use std::time::{SystemTime, UNIX_EPOCH};

use campus_ui_state::{
    Configuracion, Documento, Entrada, Fallo, Foco, IdFoco, Modo, Momento, Pantalla, Rol, RolBoton,
    Tema, Veredicto, Vista,
};
use eframe::egui::{self, FontId, Key, RichText, TextStyle, Ui};

use crate::escrituras::Escrituras;
use crate::motor::{Motor, SinMotor};
use crate::pintura;

/// El reloj de la ventana. En las pruebas se fija para que la caducidad sea determinista.
#[derive(Debug, Clone, Copy, Default)]
pub struct Reloj {
    fijo: Option<Momento>,
}

impl Reloj {
    /// El reloj del sistema.
    #[must_use]
    pub fn del_sistema() -> Self {
        Self { fijo: None }
    }

    /// Un reloj parado en un instante, para las pruebas.
    #[must_use]
    pub fn fijo(momento: Momento) -> Self {
        Self {
            fijo: Some(momento),
        }
    }

    /// Qué hora es, en segundos desde la época.
    #[must_use]
    pub fn ahora(&self) -> Momento {
        self.fijo.unwrap_or_else(|| {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |transcurrido| transcurrido.as_secs())
        })
    }
}

/// La ventana del Campus. Es un `eframe::App` y no sabe nada del Campus.
pub struct Panel {
    motor: Box<dyn Motor>,
    escrituras: Box<dyn Escrituras>,
    documento: Documento,
    /// El modo del binario: lo que se puede ofrecer depende de esto y de nada más.
    modo: Modo,
    /// La pantalla que se está viendo.
    pantalla: Pantalla,
    foco: Foco,
    tema: Tema,
    fallo: Option<Fallo>,
    aviso: Option<String>,
    reloj: Reloj,
    estilo_aplicado: Option<Tema>,
}

impl std::fmt::Debug for Panel {
    fn fmt(&self, destino: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        destino
            .debug_struct("Panel")
            .field("modo", &self.modo)
            .field("pantalla", &self.pantalla)
            .field("tema", &self.tema)
            .field("campus", &self.documento.campus)
            .field("fallo", &self.fallo)
            .field("aviso", &self.aviso)
            .finish_non_exhaustive()
    }
}

impl Panel {
    /// La ventana, con su motor, su costura de escrituras y el modo del binario.
    ///
    /// El modo se pasa explícito a propósito: es lo que decide qué se puede ofrecer, y un valor por
    /// defecto silencioso es exactamente el error que hacía que la ventana prometiera una sesión
    /// que no tenía detrás.
    #[must_use]
    pub fn nuevo(
        mut motor: Box<dyn Motor>,
        escrituras: Box<dyn Escrituras>,
        modo: Modo,
        tema: Tema,
        reloj: Reloj,
    ) -> Self {
        let (documento, fallo) = match motor.consultar() {
            Ok(documento) => (documento, None),
            Err(fallo) => (Documento::cargando(), Some(fallo)),
        };
        let foco = Foco::nuevo(Vec::new());
        Self {
            motor,
            escrituras,
            documento,
            modo,
            pantalla: Pantalla::Principal,
            foco,
            tema,
            fallo,
            aviso: None,
            reloj,
            estilo_aplicado: None,
        }
    }

    /// La ventana del modo cerrado: sin motor de acceso y sin escrituras.
    #[must_use]
    pub fn cerrado(tema: Tema, reloj: Reloj) -> Self {
        Self::nuevo(
            Box::new(SinMotor::nuevo()),
            Box::new(crate::escrituras::SoloLectura),
            Modo::Cerrado,
            tema,
            reloj,
        )
    }

    /// La ventana con un aviso a la vista.
    ///
    /// Lo usa el modo de demostración para decirlo en la propia ventana: los datos son inventados y
    /// no hay ninguna sesión detrás.
    #[must_use]
    pub fn con_aviso(mut self, aviso: &str) -> Self {
        self.aviso = Some(aviso.to_owned());
        self
    }

    /// El documento que se está enseñando.
    #[must_use]
    pub fn documento(&self) -> &Documento {
        &self.documento
    }

    /// El tema puesto.
    #[must_use]
    pub fn tema(&self) -> Tema {
        self.tema
    }

    /// El modo del binario.
    #[must_use]
    pub fn modo(&self) -> Modo {
        self.modo
    }

    /// La pantalla que se está viendo.
    #[must_use]
    pub fn pantalla_actual(&self) -> Pantalla {
        self.pantalla
    }

    /// La pantalla de configuración, con lo que se sabe de la credencial.
    #[must_use]
    pub fn configuracion(&self) -> Configuracion {
        Configuracion::desde(self.modo, &self.documento)
    }

    /// Qué tiene el foco.
    #[must_use]
    pub fn enfocado(&self) -> Option<IdFoco> {
        self.foco.actual()
    }

    /// La vista que se pintaría ahora mismo, con el foco donde está.
    #[must_use]
    pub fn vista(&self) -> Vista {
        let peticion = self.escrituras.peticion();
        let configuracion = self.configuracion();
        Vista::desde(Entrada {
            documento: &self.documento,
            modo: self.modo,
            pantalla: self.pantalla,
            configuracion: &configuracion,
            enfocado: self.foco.actual(),
            peticion: peticion.as_ref(),
            tema: self.tema,
            fallo: self.fallo.as_ref(),
            actividad: self.aviso.as_deref(),
        })
    }

    /// Las pantallas como texto, sin abrir ventana: la del estado y después la de la
    /// configuración. Sirve para comprobar el binario de verdad en CI y para quien use un lector
    /// de pantalla de terminal.
    ///
    /// No toca el motor ni la GPU: solo compone los textos que ya están decididos en
    /// [`campus_ui_state`], así que contesta igual en un servidor sin pantalla.
    #[must_use]
    pub fn resumen(&self) -> String {
        let principal = self.vista().texto_completo();
        let configuracion = self.configuracion().texto_completo();
        format!("{principal}\n\n{configuracion}")
    }

    /// Ejecuta una orden del contrato, como si se hubiera pulsado su botón.
    ///
    /// En modo cerrado no hay ninguna orden que ejecutar y se dice: la ventana no puede pedir
    /// entrar en el Campus cuando no tiene con qué.
    pub fn ordenar(&mut self, orden: &str) {
        self.aviso = None;
        if !self.modo.admite_sesion() {
            self.fallo = Some(Fallo::propio(&format!(
                "En modo cerrado no hay motor de acceso, así que «{orden}» no se puede cumplir. No \
                 se ha abierto nada y no se ha guardado nada."
            )));
            return;
        }
        match self.motor.ordenar(orden) {
            Ok(documento) => {
                self.documento = documento;
                self.fallo = None;
            }
            Err(fallo) => self.fallo = Some(fallo),
        }
    }

    /// Decide la escritura pendiente, si hay alguna.
    pub fn decidir(&mut self, veredicto: Veredicto) {
        let Some(peticion) = self.escrituras.peticion() else {
            self.aviso = Some("No hay ninguna escritura pendiente de aprobación.".to_owned());
            return;
        };
        match self
            .escrituras
            .decidir(peticion.id, veredicto, self.reloj.ahora())
        {
            Ok(()) => {
                self.aviso = Some(match veredicto {
                    Veredicto::Aprobar => {
                        "Aprobación enviada. La escritura la hace el motor, no esta ventana."
                            .to_owned()
                    }
                    Veredicto::Rechazar => "Rechazada. No se ha escrito nada.".to_owned(),
                });
                self.fallo = None;
            }
            Err(veto) => {
                self.aviso = Some(veto.texto().to_owned());
            }
        }
    }

    /// Cambia de tema y lo apunta.
    pub fn cambiar_tema(&mut self) {
        self.tema = self.tema.siguiente();
    }

    fn aplicar_estilo(&mut self, ctx: &egui::Context) {
        if self.estilo_aplicado == Some(self.tema) {
            return;
        }
        let paleta = campus_ui_state::Paleta::de(self.tema);
        // El tema de la ventana manda: no se hereda el del sistema, para que claro sea claro.
        ctx.set_theme(match self.tema {
            Tema::Claro => egui::ThemePreference::Light,
            Tema::Oscuro | Tema::AltoContraste => egui::ThemePreference::Dark,
        });
        let mut visuales = match self.tema {
            Tema::Claro => egui::Visuals::light(),
            Tema::Oscuro | Tema::AltoContraste => egui::Visuals::dark(),
        };
        let texto = pintura::a_egui(paleta.color(Rol::Texto));
        let fondo = pintura::a_egui(paleta.color(Rol::Fondo));
        let primario = pintura::a_egui(paleta.color(Rol::Primario));
        visuales.override_text_color = Some(texto);
        visuales.panel_fill = fondo;
        visuales.window_fill = fondo;
        visuales.extreme_bg_color = fondo;
        visuales.hyperlink_color = primario;
        visuales.selection.bg_fill = primario;
        visuales.selection.stroke.color = pintura::a_egui(paleta.color(Rol::SobrePrimario));
        ctx.set_visuals(visuales);
        ctx.all_styles_mut(|estilo| {
            estilo
                .text_styles
                .insert(TextStyle::Heading, FontId::proportional(24.0));
            estilo
                .text_styles
                .insert(TextStyle::Body, FontId::proportional(14.0));
            estilo
                .text_styles
                .insert(TextStyle::Small, FontId::proportional(12.0));
            estilo.spacing.item_spacing = egui::vec2(8.0, 6.0);
            estilo.spacing.button_padding = egui::vec2(12.0, 8.0);
        });
        self.estilo_aplicado = Some(self.tema);
    }

    /// Devuelve si este fotograma ha habido una tecla que mueva el foco. Cuando la hay, egui está
    /// a mitad de su propio recorrido y no hay que devolver el foco al principio: se pisaría.
    fn teclado(&mut self, ui: &Ui, vista: &Vista) -> bool {
        let (activar, cancelar, mueve_foco) = ui.input(|entrada| {
            (
                entrada.key_pressed(Key::Enter) || entrada.key_pressed(Key::Space),
                entrada.key_pressed(Key::Escape),
                entrada.key_pressed(Key::Tab)
                    || entrada.key_pressed(Key::ArrowUp)
                    || entrada.key_pressed(Key::ArrowDown)
                    || entrada.key_pressed(Key::ArrowLeft)
                    || entrada.key_pressed(Key::ArrowRight),
            )
        });
        if cancelar {
            // Escape cierra lo de arriba, no la ventana: primero la pantalla de configuración,
            // después el aviso o el fallo.
            if self.pantalla == Pantalla::Configuracion {
                self.pantalla = Pantalla::Principal;
            } else {
                self.aviso = None;
                self.fallo = None;
            }
        }
        if activar && let Some(id) = self.foco.actual() {
            self.activar(vista, id);
        }
        mueve_foco
    }

    fn activar(&mut self, vista: &Vista, id: IdFoco) {
        let Some(boton) = vista.botones.iter().find(|boton| boton.id == id) else {
            return;
        };
        let clave = boton.clave.clone();
        match boton.rol {
            // Navegar no es una orden del contrato: no se le pide nada al motor.
            RolBoton::Navegacion => {
                self.pantalla = match id {
                    IdFoco::Configuracion => Pantalla::Configuracion,
                    _ => Pantalla::Principal,
                };
                self.fallo = None;
                self.aviso = None;
            }
            RolBoton::Tema => self.cambiar_tema(),
            RolBoton::Aprobar => self.decidir(Veredicto::Aprobar),
            RolBoton::Rechazar => self.decidir(Veredicto::Rechazar),
            RolBoton::Principal | RolBoton::Secundaria => self.ordenar(&clave),
        }
    }

    fn contenido(&self, ui: &mut Ui, vista: &Vista) -> Pintado {
        let paleta = campus_ui_state::Paleta::de(self.tema);
        let texto = pintura::a_egui(paleta.color(Rol::Texto));
        let suave = pintura::a_egui(paleta.color(Rol::TextoSuave));
        let mut pintado = Pintado::default();
        egui::Frame::new().inner_margin(20).show(ui, |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.label(RichText::new(&vista.titulo).size(24.0).color(texto));
                    // El modo va antes que cualquier oferta: es la verdad del binario.
                    let tinta_modo = if vista.modo.es_demostracion() {
                        pintura::a_egui(paleta.color(Rol::Aviso))
                    } else {
                        suave
                    };
                    ui.label(
                        RichText::new(&vista.modo_etiqueta)
                            .size(13.0)
                            .color(tinta_modo)
                            .strong(),
                    );
                    ui.label(RichText::new(&vista.modo_detalle).size(12.0).color(suave));
                    if vista.pantalla == Pantalla::Configuracion {
                        pintura::separador(ui, paleta);
                        for bloque in &vista.configuracion.bloques {
                            ui.label(RichText::new(bloque.titulo).size(15.0).color(texto));
                            for parrafo in &bloque.parrafos {
                                ui.label(RichText::new(*parrafo).size(12.0).color(suave));
                            }
                            ui.add_space(6.0);
                        }
                        self.fallo(ui, vista);
                        ui.add_space(12.0);
                        pintado.botones(ui, vista, paleta);
                        return;
                    }
                    if !vista.explicacion.is_empty() {
                        ui.label(RichText::new(&vista.explicacion).size(14.0).color(suave));
                    }
                    pintura::separador(ui, paleta);
                    self.conexiones(ui, vista);
                    if !vista.avisos.is_empty() {
                        pintura::separador(ui, paleta);
                        for aviso in &vista.avisos {
                            ui.label(RichText::new(format!("· {aviso}")).size(12.0).color(suave));
                        }
                    }
                    if let Some(actividad) = &vista.actividad {
                        ui.label(RichText::new(actividad).size(13.0).color(texto));
                    }
                    self.fallo(ui, vista);
                    pintura::separador(ui, paleta);
                    ui.label(
                        RichText::new(&vista.escrituras_titulo)
                            .size(14.0)
                            .color(texto),
                    );
                    ui.label(
                        RichText::new(&vista.escrituras_detalle)
                            .size(12.0)
                            .color(suave),
                    );
                    if let Some(peticion) = &vista.peticion {
                        ui.label(
                            RichText::new("Escritura pendiente de tu aprobación")
                                .size(15.0)
                                .color(texto),
                        );
                        ui.label(RichText::new(&peticion.resumen).size(14.0).color(texto));
                        for (nombre, valor) in &peticion.detalle {
                            ui.label(
                                RichText::new(format!("{nombre}: {valor}"))
                                    .size(12.0)
                                    .color(suave),
                            );
                        }
                        ui.label(
                            RichText::new("Si no decides, no se escribe nada.")
                                .size(12.0)
                                .color(suave),
                        );
                    }
                    pintado.botones(ui, vista, paleta);
                });
        });
        pintado
    }

    fn conexiones(&self, ui: &mut Ui, vista: &Vista) {
        let paleta = campus_ui_state::Paleta::de(self.tema);
        let texto = pintura::a_egui(paleta.color(Rol::Texto));
        let suave = pintura::a_egui(paleta.color(Rol::TextoSuave));
        for fila in &vista.conexiones {
            ui.horizontal(|ui| {
                pintura::punto(ui, fila.tono, paleta);
                ui.label(
                    RichText::new(&fila.nombre_accesible)
                        .size(15.0)
                        .color(texto),
                );
            });
            ui.label(RichText::new(&fila.detalle).size(12.0).color(suave));
            ui.add_space(6.0);
        }
    }

    fn fallo(&self, ui: &mut Ui, vista: &Vista) {
        let paleta = campus_ui_state::Paleta::de(self.tema);
        let Some(fallo) = &vista.fallo else {
            return;
        };
        ui.label(
            RichText::new(&fallo.titulo)
                .size(15.0)
                .color(pintura::a_egui(paleta.color(Rol::Fallo))),
        );
        ui.label(
            RichText::new(&fallo.explicacion)
                .size(12.0)
                .color(pintura::a_egui(paleta.color(Rol::TextoSuave))),
        );
        if let Some(arreglo) = fallo.arreglo {
            ui.label(
                RichText::new(format!("Qué se puede hacer: {}.", arreglo.texto()))
                    .size(12.0)
                    .color(pintura::a_egui(paleta.color(Rol::TextoSuave))),
            );
        }
    }

    fn sincronizar_foco(
        &mut self,
        ui: &Ui,
        respuestas: &[(IdFoco, egui::Response)],
        mueve_foco: bool,
    ) {
        let enfocado = ui.memory(egui::Memory::focused);
        let encontrado = enfocado.and_then(|id| {
            respuestas
                .iter()
                .find(|(_, respuesta)| respuesta.id == id)
                .map(|(foco, _)| *foco)
        });
        if let Some(foco) = encontrado {
            self.foco.enfocar(foco);
            return;
        }
        if mueve_foco {
            // egui está dando la vuelta al anillo: el foco llegará solo en el fotograma siguiente.
            return;
        }
        // Sin foco y sin teclas de por medio (arranque, Escape, cambio de pantalla): el primero
        // del anillo, que es la acción principal. Una ventana sin foco no se maneja con el teclado.
        if let Some((foco, respuesta)) = respuestas.first() {
            respuesta.request_focus();
            self.foco.enfocar(*foco);
        }
    }
}

impl eframe::App for Panel {
    fn ui(&mut self, ui: &mut Ui, _marco: &mut eframe::Frame) {
        self.aplicar_estilo(ui.ctx());
        // Se pregunta al motor al principio del fotograma: lo que empieza en este fotograma no
        // salta a «conectado» sin enseñar antes el «conectando».
        self.avanzar_si_ocupado(ui);
        // El anillo se ajusta a lo que hay en pantalla antes de pintar: un botón que desaparece no
        // puede llevarse el foco.
        let vista = self.vista();
        self.foco.ajustar(vista.orden_de_foco());
        let vista = self.vista();
        let mueve_foco = self.teclado(ui, &vista);
        let vista = self.vista();
        pintura::fondo(ui, campus_ui_state::Paleta::de(self.tema));
        let pintado = self.contenido(ui, &vista);
        if let Some(id) = pintado.pulsado {
            self.activar(&vista, id);
        }
        self.sincronizar_foco(ui, &pintado.respuestas, mueve_foco);
    }
}

impl Panel {
    /// Mientras hay un intento en marcha se pregunta al motor y se pide un repintado con calma.
    /// En reposo no se pide nada: la ventana parada no gasta CPU.
    fn avanzar_si_ocupado(&mut self, ui: &Ui) {
        // Sin motor de acceso no hay nada que preguntar: el modo cerrado no gasta ni un fotograma.
        if !self.modo.admite_sesion() || !self.documento.campus.en_marcha() {
            return;
        }
        if let Ok(documento) = self.motor.consultar() {
            self.documento = documento;
        }
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(150));
    }
}

/// Lo que deja un pintado: qué se pulsó con el ratón y qué controles existen.
#[derive(Debug, Default)]
struct Pintado {
    pulsado: Option<IdFoco>,
    respuestas: Vec<(IdFoco, egui::Response)>,
}

impl Pintado {
    /// Pinta los botones de la vista en su orden y apunta lo que se pulse. Es el mismo recorrido en
    /// las dos pantallas: una lista, un orden y ninguna excepción.
    fn botones(&mut self, ui: &mut Ui, vista: &Vista, paleta: campus_ui_state::Paleta) {
        ui.add_space(12.0);
        for boton in &vista.botones {
            let respuesta = pintura::boton(ui, boton, paleta);
            if respuesta.clicked() {
                self.pulsado = Some(boton.id);
            }
            self.respuestas.push((boton.id, respuesta));
            ui.add_space(4.0);
        }
    }
}
