//! Janela nativa (Stage 11.2): objeto opaco `Janela` sobre Win32
//! (user32/gdi32 via FFI direta, sem crate e sem C para o usuário).
//! Fora do Windows, `janela_criar` devolve erro nomeado — a API Nebula
//! (`stdlib/janela.neb`) é a fachada estável.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

use crate::ops::{a_int, a_str, native_object_member};
use crate::value::{DictVal, Env, NativeError, NativeMethod, NativeObject, NativeResult, Value};

pub struct JanelaInner {
    pub largura: i32,
    pub altura: i32,
    pub fechada: bool,
    pub pixels: Vec<u32>,
    pub estado_teclas: HashMap<String, bool>,
    #[cfg(windows)]
    pub hwnd: isize,
    #[cfg(windows)]
    pub mem_dc: isize,
    #[cfg(windows)]
    pub dib: isize,
    #[cfg(windows)]
    pub bits: *mut u32,
}

#[derive(Clone)]
struct EventoRaw {
    tipo: String,
    tecla: Option<String>,
    x: i32,
    y: i32,
    botao: Option<String>,
    pressionado: bool,
}

#[cfg(windows)]
thread_local! {
    static FILAS: RefCell<HashMap<isize, Rc<RefCell<VecDeque<EventoRaw>>>>> = RefCell::new(HashMap::new());
    static MOUSE_POS: RefCell<HashMap<isize, (i32, i32)>> = RefCell::new(HashMap::new());
}

#[cfg(windows)]
fn fila_de(hwnd: isize) -> Rc<RefCell<VecDeque<EventoRaw>>> {
    FILAS.with(|f| f.borrow_mut().entry(hwnd).or_insert_with(|| Rc::new(RefCell::new(VecDeque::new()))).clone())
}

fn err_valor(msg: String) -> NativeError {
    NativeError::typed("Erro de Valor", msg)
}

fn inner_mut(obj: &NativeObject) -> std::cell::RefMut<'_, JanelaInner> {
    std::cell::RefMut::map(obj.inner.borrow_mut(), |any| any.downcast_mut::<JanelaInner>().expect("inner de Janela"))
}

fn arg_int(args: &[Value], i: usize, nome: &str) -> Result<i64, NativeError> {
    a_int(args, i).map_err(|m| NativeError::Msg(m)).map_err(|e| match e {
        NativeError::Msg(m) => NativeError::Msg(m.replace("número", nome)),
        other => other,
    })
}

fn dict_evento(ev: &EventoRaw) -> Value {
    let mut d = DictVal::new();
    let _ = d.set(Value::Str("tipo".to_string()), Value::Str(ev.tipo.clone()));
    let _ = d.set(Value::Str("tecla".to_string()), ev.tecla.clone().map(Value::Str).unwrap_or(Value::Null));
    let _ = d.set(Value::Str("x".to_string()), Value::Int(ev.x as i64));
    let _ = d.set(Value::Str("y".to_string()), Value::Int(ev.y as i64));
    let _ = d.set(Value::Str("botao".to_string()), ev.botao.clone().map(Value::Str).unwrap_or(Value::Null));
    let _ = d.set(Value::Str("pressionado".to_string()), Value::Bool(ev.pressionado));
    Value::Dict(Rc::new(RefCell::new(d)))
}

#[cfg(windows)]
mod win {
    use std::os::raw::c_void;
    pub type HWND = isize;
    pub type HDC = isize;
    pub type WPARAM = usize;
    pub type LPARAM = isize;
    pub type LRESULT = isize;
    pub type WndProc = extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;
    #[repr(C)]
    pub struct WNDCLASSW {
        pub style: u32,
        pub lpfn_wnd_proc: WndProc,
        pub cb_cls_extra: i32,
        pub cb_wnd_extra: i32,
        pub h_instance: isize,
        pub h_icon: isize,
        pub h_cursor: isize,
        pub hbr_background: isize,
        pub menu_name: *const u16,
        pub class_name: *const u16,
    }
    #[repr(C)]
    pub struct POINT {
        pub x: i32,
        pub y: i32,
    }
    #[repr(C)]
    pub struct RECT {
        pub left: i32,
        pub top: i32,
        pub right: i32,
        pub bottom: i32,
    }
    #[repr(C)]
    pub struct BITMAPINFOHEADER {
        pub bi_size: u32,
        pub bi_width: i32,
        pub bi_height: i32,
        pub bi_planes: u16,
        pub bi_bit_count: u16,
        pub bi_compression: u32,
        pub bi_size_image: u32,
        pub bi_x_pels_per_meter: i32,
        pub bi_y_pels_per_meter: i32,
        pub bi_clr_used: u32,
        pub bi_clr_important: u32,
    }
    #[link(name = "user32")]
    extern "system" {
        pub fn RegisterClassW(wnd_class: *const WNDCLASSW) -> u16;
        pub fn CreateWindowExW(ex_style: u32, class_name: *const u16, window_name: *const u16, style: u32, x: i32, y: i32, width: i32, height: i32, parent: HWND, menu: isize, instance: isize, param: *const c_void) -> HWND;
        pub fn DestroyWindow(hwnd: HWND) -> i32;
        pub fn ShowWindow(hwnd: HWND, cmd_show: i32) -> i32;
        pub fn UpdateWindow(hwnd: HWND) -> i32;
        pub fn IsWindow(hwnd: HWND) -> i32;
        pub fn DefWindowProcW(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT;
        pub fn PeekMessageW(msg: *mut u8, hwnd: HWND, min: u32, max: u32, remove: u32) -> i32;
        pub fn TranslateMessage(msg: *const u8) -> i32;
        pub fn DispatchMessageW(msg: *const u8) -> LRESULT;
        pub fn GetDC(hwnd: HWND) -> HDC;
        pub fn ReleaseDC(hwnd: HWND, dc: HDC) -> i32;
        pub fn GetAsyncKeyState(vkey: i32) -> i16;
        pub fn GetForegroundWindow() -> HWND;
        pub fn GetCursorPos(point: *mut POINT) -> i32;
        pub fn ScreenToClient(hwnd: HWND, point: *mut POINT) -> i32;
        pub fn GetClientRect(hwnd: HWND, rect: *mut RECT) -> i32;
        pub fn GetWindowRect(hwnd: HWND, rect: *mut RECT) -> i32;
        pub fn SetWindowPos(hwnd: HWND, after: HWND, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32;
    }
    #[link(name = "gdi32")]
    extern "system" {
        pub fn CreateCompatibleDC(dc: HDC) -> HDC;
        pub fn DeleteDC(dc: HDC) -> i32;
        pub fn CreateDIBSection(dc: HDC, info: *const BITMAPINFOHEADER, usage: u32, bits: *mut *mut c_void, section: isize, offset: u32) -> isize;
        pub fn SelectObject(dc: HDC, obj: isize) -> isize;
        pub fn DeleteObject(obj: isize) -> i32;
        pub fn BitBlt(dest: HDC, x: i32, y: i32, w: i32, h: i32, src: HDC, sx: i32, sy: i32, rop: u32) -> i32;
        pub fn StretchBlt(dest: HDC, x: i32, y: i32, w: i32, h: i32, src: HDC, sx: i32, sy: i32, sw: i32, sh: i32, rop: u32) -> i32;
        pub fn PatBlt(dc: HDC, x: i32, y: i32, w: i32, h: i32, rop: u32) -> i32;
        pub fn SetStretchBltMode(dc: HDC, mode: i32) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        pub fn GetModuleHandleW(name: *const u16) -> isize;
        pub fn GetLastError() -> u32;
    }
    pub const WS_OVERLAPPEDWINDOW: u32 = 0x00CF_0000;
    pub const CW_USEDEFAULT: i32 = -2147483648;
    pub const SW_SHOW: i32 = 5;
    pub const PM_REMOVE: u32 = 0x0001;
    pub const SRCCOPY: u32 = 0x00CC0020;
    pub const DIB_RGB_COLORS: u32 = 0;
    pub const WM_KEYDOWN: u32 = 0x0100;
    pub const WM_KEYUP: u32 = 0x0101;
    pub const WM_MOUSEMOVE: u32 = 0x0200;
    pub const WM_LBUTTONDOWN: u32 = 0x0201;
    pub const WM_LBUTTONUP: u32 = 0x0202;
    pub const WM_RBUTTONDOWN: u32 = 0x0204;
    pub const WM_RBUTTONUP: u32 = 0x0205;
    pub const WM_MBUTTONDOWN: u32 = 0x0207;
    pub const WM_MBUTTONUP: u32 = 0x0208;
    pub const WM_CLOSE: u32 = 0x0010;
    pub const WM_DESTROY: u32 = 0x0002;
    pub const WM_SIZE: u32 = 0x0005;
    pub const SWP_NOMOVE: u32 = 0x0002;
    pub const SWP_NOZORDER: u32 = 0x0004;
}

#[cfg(windows)]
fn vk_nome(vk: usize) -> String {
    match vk {
        65..=90 => (((vk - 65) as u8 + b'a') as char).to_string(),
        48..=57 => (((vk - 48) as u8 + b'0') as char).to_string(),
        32 => "espaço".to_string(),
        13 => "enter".to_string(),
        27 => "escape".to_string(),
        38 => "cima".to_string(),
        40 => "baixo".to_string(),
        37 => "esquerda".to_string(),
        39 => "direita".to_string(),
        16 => "shift".to_string(),
        17 => "control".to_string(),
        18 => "alt".to_string(),
        9 => "tab".to_string(),
        8 => "voltar".to_string(),
        _ => format!("codigo{}", vk),
    }
}

#[cfg(windows)]
extern "system" fn wnd_proc(hwnd: win::HWND, msg: u32, wp: win::WPARAM, lp: win::LPARAM) -> win::LRESULT {
    use win::*;
    let fila = fila_de(hwnd);
    match msg {
        WM_KEYDOWN => {
            fila.borrow_mut().push_back(EventoRaw { tipo: "tecla".to_string(), tecla: Some(vk_nome(wp)), x: 0, y: 0, botao: None, pressionado: true });
            0
        }
        WM_KEYUP => {
            fila.borrow_mut().push_back(EventoRaw { tipo: "solte".to_string(), tecla: Some(vk_nome(wp)), x: 0, y: 0, botao: None, pressionado: false });
            0
        }
        WM_MOUSEMOVE => {
            let x = (lp & 0xFFFF) as i32;
            let y = ((lp >> 16) & 0xFFFF) as i32;
            MOUSE_POS.with(|m| { m.borrow_mut().insert(hwnd, (x, y)); });
            queue_mouse(&fila, "mouse_mover", x, y, None, false);
            unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
        }
        WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONDOWN | WM_RBUTTONUP | WM_MBUTTONDOWN | WM_MBUTTONUP => {
            let botao = if msg == WM_LBUTTONDOWN || msg == WM_LBUTTONUP { "esquerda" } else if msg == WM_RBUTTONDOWN || msg == WM_RBUTTONUP { "direita" } else { "meio" };
            let pressionado = msg == WM_LBUTTONDOWN || msg == WM_RBUTTONDOWN || msg == WM_MBUTTONDOWN;
            let x = (lp & 0xFFFF) as i32;
            let y = ((lp >> 16) & 0xFFFF) as i32;
            queue_mouse(&fila, "mouse_botao", x, y, Some(botao.to_string()), pressionado);
            0
        }
        WM_SIZE => {
            let w = (lp & 0xFFFF) as i32;
            let h = ((lp >> 16) & 0xFFFF) as i32;
            if w > 0 && h > 0 {
                fila.borrow_mut().push_back(EventoRaw { tipo: "redimensionar".to_string(), tecla: None, x: w, y: h, botao: None, pressionado: false });
            }
            0
        }
        WM_CLOSE => unsafe {
            DestroyWindow(hwnd);
            0
        },
        WM_DESTROY => {
            fila.borrow_mut().push_back(EventoRaw { tipo: "fechar".to_string(), tecla: None, x: 0, y: 0, botao: None, pressionado: false });
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

#[cfg(windows)]
fn queue_mouse(fila: &Rc<RefCell<VecDeque<EventoRaw>>>, tipo: &str, x: i32, y: i32, botao: Option<String>, pressionado: bool) {
    fila.borrow_mut().push_back(EventoRaw { tipo: tipo.to_string(), tecla: None, x, y, botao, pressionado });
}

#[cfg(windows)]
fn bombear(hwnd: isize) {
    unsafe {
        let mut buf = [0u8; 64];
        while win::PeekMessageW(buf.as_mut_ptr(), hwnd, 0, 0, win::PM_REMOVE) != 0 {
            win::TranslateMessage(buf.as_ptr());
            win::DispatchMessageW(buf.as_ptr());
        }
    }
}

/// Retângulo de destino (letterbox): buffer lógico centrado na
/// área-cliente mantendo a proporção (barras pretas nas sobras).
#[cfg(windows)]
fn ret_destino(largura: i32, altura: i32, cw: i32, ch: i32) -> (i32, i32, i32, i32) {
    if cw <= 0 || ch <= 0 || largura <= 0 || altura <= 0 { return (0, 0, largura, altura); }
    let (dw, dh) = if cw * altura <= ch * largura {
        (cw, (cw as i64 * altura as i64 / largura as i64) as i32)
    } else {
        ((ch as i64 * largura as i64 / altura as i64) as i32, ch)
    };
    ((cw - dw) / 2, (ch - dh) / 2, dw.max(1), dh.max(1))
}

/// Ajusta a janela para que a AREA-CLIENTE tenha o tamanho pedido
/// (o canvas desenhável), compensando bordas e barra de título.
#[cfg(windows)]
fn ajustar_para_cliente(hwnd: isize, largura: i32, altura: i32) {
    unsafe {
        let mut cliente = win::RECT { left: 0, top: 0, right: 0, bottom: 0 };
        let mut externa = win::RECT { left: 0, top: 0, right: 0, bottom: 0 };
        if win::GetClientRect(hwnd, &mut cliente) == 0 || win::GetWindowRect(hwnd, &mut externa) == 0 { return; }
        let atual_cx = cliente.right - cliente.left;
        let atual_cy = cliente.bottom - cliente.top;
        if atual_cx == largura && atual_cy == altura { return; }
        let nova_largura_externa = (externa.right - externa.left) + (largura - atual_cx);
        let nova_altura_externa = (externa.bottom - externa.top) + (altura - atual_cy);
        win::SetWindowPos(hwnd, 0, 0, 0, nova_largura_externa, nova_altura_externa, win::SWP_NOMOVE | win::SWP_NOZORDER);
    }
}

#[cfg(windows)]
fn registrar_classe() {
    static REG: std::sync::Once = std::sync::Once::new();
    REG.call_once(|| unsafe {
        let nome = wide("NebulaJanela");
        let wc = win::WNDCLASSW {
            style: 0,
            lpfn_wnd_proc: wnd_proc,
            cb_cls_extra: 0,
            cb_wnd_extra: 0,
            h_instance: win::GetModuleHandleW(std::ptr::null()),
            h_icon: 0,
            h_cursor: 0,
            hbr_background: 0,
            menu_name: std::ptr::null(),
            class_name: nome.as_ptr(),
        };
        win::RegisterClassW(&wc);
        std::mem::forget(nome);
    });
}

#[cfg(windows)]
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
fn destruir_inner(inner: &mut JanelaInner) {
    if inner.fechada { return; }
    inner.fechada = true;
    unsafe {
        FILAS.with(|f| { f.borrow_mut().remove(&inner.hwnd); });
        MOUSE_POS.with(|m| { m.borrow_mut().remove(&inner.hwnd); });
        if inner.dib != 0 {
            win::DeleteObject(inner.dib);
            inner.dib = 0;
        }
        if inner.mem_dc != 0 {
            win::DeleteDC(inner.mem_dc);
            inner.mem_dc = 0;
        }
        if inner.hwnd != 0 {
            win::DestroyWindow(inner.hwnd);
            inner.hwnd = 0;
        }
    }
}

#[cfg(not(windows))]
fn destruir_inner(_inner: &mut JanelaInner) {}

fn fechar_inner(obj: &NativeObject) {
    let mut inner = inner_mut(obj);
    destruir_inner(&mut inner);
}

fn criar_janela(titulo: &str, largura: i32, altura: i32) -> NativeResult {
    #[cfg(windows)]
    {
        registrar_classe();
        let nome_classe = wide("NebulaJanela");
        let titulo_w = wide(titulo);
        let hwnd = unsafe {
            win::CreateWindowExW(
                0, nome_classe.as_ptr(), titulo_w.as_ptr(), win::WS_OVERLAPPEDWINDOW,
                win::CW_USEDEFAULT, win::CW_USEDEFAULT, largura, altura,
                0, 0, win::GetModuleHandleW(std::ptr::null()), std::ptr::null(),
            )
        };
        if hwnd == 0 {
            let e = unsafe { win::GetLastError() };
            return Err(NativeError::typed("Erro de Processo", format!("não consegui criar a janela (erro Win32 {})", e)));
        }
        unsafe {
            win::ShowWindow(hwnd, win::SW_SHOW);
            win::UpdateWindow(hwnd);
        }
        ajustar_para_cliente(hwnd, largura, altura);
        bombear(hwnd);
        let mut inner = JanelaInner {
            largura, altura, fechada: false,
            pixels: vec![0; (largura * altura) as usize],
            estado_teclas: HashMap::new(),
            hwnd, mem_dc: 0, dib: 0, bits: std::ptr::null_mut(),
        };
        unsafe {
            let dc = win::GetDC(hwnd);
            let mem = win::CreateCompatibleDC(dc);
            let info = win::BITMAPINFOHEADER {
                bi_size: 40, bi_width: largura, bi_height: -altura,
                bi_planes: 1, bi_bit_count: 32, bi_compression: 0,
                bi_size_image: 0, bi_x_pels_per_meter: 0, bi_y_pels_per_meter: 0,
                bi_clr_used: 0, bi_clr_important: 0,
            };
            let mut bits: *mut std::os::raw::c_void = std::ptr::null_mut();
            let dib = win::CreateDIBSection(mem, &info, win::DIB_RGB_COLORS, &mut bits, 0, 0);
            if dib != 0 {
                win::SelectObject(mem, dib);
            }
            inner.mem_dc = mem;
            inner.dib = dib;
            inner.bits = bits as *mut u32;
            win::ReleaseDC(hwnd, dc);
        }
        let obj = NativeObject::new("Janela", inner, metodos_janela());
        let obj = NativeObject::with_drop(obj, Rc::new(|g| {
            if let Some(inner) = g.downcast_mut::<JanelaInner>() {
                destruir_inner(inner);
            }
        }));
        return Ok(Value::NativeObject(obj));
    }
    #[cfg(not(windows))]
    {
        let _ = (titulo, largura, altura);
        Err(NativeError::typed("Erro de Processo", "janela disponível apenas no Windows nesta versão".to_string()))
    }
}

fn cor_de(args: &[Value], i: usize) -> Result<u32, NativeError> {
    let v = arg_int(args, i, "cor")?;
    Ok((v & 0xFF_FFFF) as u32)
}

fn metodos_janela() -> Vec<NativeMethod> {
    vec![
        NativeMethod { name: "fechar", min_args: 0, max_args: 0, f: Rc::new(|obj, _args| { fechar_inner(obj); Ok(Value::Null) }) },
        NativeMethod { name: "esta_aberta", min_args: 0, max_args: 0, f: Rc::new(|obj, _args| {
            let inner = inner_mut(obj);
            #[cfg(windows)]
            let aberta = !inner.fechada && inner.hwnd != 0 && unsafe { win::IsWindow(inner.hwnd) } != 0;
            #[cfg(not(windows))]
            let aberta = !inner.fechada;
            Ok(Value::Bool(aberta))
        }) },
        NativeMethod { name: "largura", min_args: 0, max_args: 0, f: Rc::new(|obj, _args| Ok(Value::Int(inner_mut(obj).largura as i64))) },
        NativeMethod { name: "altura", min_args: 0, max_args: 0, f: Rc::new(|obj, _args| Ok(Value::Int(inner_mut(obj).altura as i64))) },
        NativeMethod { name: "esperar_evento", min_args: 1, max_args: 1, f: Rc::new(|obj, args| m_esperar_evento(obj, &args)) },
        NativeMethod { name: "tecla_pressionada", min_args: 1, max_args: 1, f: Rc::new(|obj, args| m_tecla_borda(obj, &args)) },
        NativeMethod { name: "tecla_esta_pressionada", min_args: 1, max_args: 1, f: Rc::new(|obj, args| m_tecla(obj, &args)) },
        NativeMethod { name: "redimensionar", min_args: 2, max_args: 2, f: Rc::new(|obj, args| m_redimensionar(obj, &args)) },
        NativeMethod { name: "mouse_x", min_args: 0, max_args: 0, f: Rc::new(|obj, _args| Ok(Value::Int(mouse_pos(obj).0 as i64))) },
        NativeMethod { name: "mouse_y", min_args: 0, max_args: 0, f: Rc::new(|obj, _args| Ok(Value::Int(mouse_pos(obj).1 as i64))) },
        NativeMethod { name: "mouse_botao_pressionado", min_args: 1, max_args: 1, f: Rc::new(|obj, args| m_mouse_botao(obj, &args)) },
        NativeMethod { name: "definir_pixel", min_args: 3, max_args: 3, f: Rc::new(|obj, args| m_definir_pixel(obj, &args)) },
        NativeMethod { name: "obter_pixel", min_args: 2, max_args: 2, f: Rc::new(|obj, args| m_obter_pixel(obj, &args)) },
        NativeMethod { name: "limpar", min_args: 1, max_args: 1, f: Rc::new(|obj, args| {
            let cor = cor_de(&args, 0)?;
            let mut inner = inner_mut(obj);
            for p in inner.pixels.iter_mut() { *p = cor; }
            Ok(Value::Null)
        }) },
        NativeMethod { name: "retangulo_preenchido", min_args: 5, max_args: 5, f: Rc::new(|obj, args| m_retangulo(obj, &args)) },
        NativeMethod { name: "mostrar", min_args: 0, max_args: 0, f: Rc::new(|obj, _args| { m_mostrar(obj); Ok(Value::Null) }) },
        NativeMethod { name: "desenhar_imagem", min_args: 3, max_args: 3, f: Rc::new(|obj, args| m_desenhar_imagem(obj, &args)) },
    ]
}

fn mouse_pos(obj: &NativeObject) -> (i32, i32) {
    #[cfg(windows)]
    {
        let inner = inner_mut(obj);
        if inner.hwnd != 0 && !inner.fechada {
            let hwnd = inner.hwnd;
            let (largura, altura) = (inner.largura, inner.altura);
            drop(inner);
            let mut pt = win::POINT { x: 0, y: 0 };
            unsafe {
                if win::GetCursorPos(&mut pt) != 0 {
                    win::ScreenToClient(hwnd, &mut pt);
                    // Mapeia da área-cliente (letterbox) para as
                    // coordenadas lógicas do buffer.
                    let (cw, ch) = tamanho_cliente(hwnd);
                    if cw > 0 && ch > 0 && (cw != largura || ch != altura) {
                        let (dx, dy, dw, dh) = ret_destino(largura, altura, cw, ch);
                        let lx = ((pt.x - dx) as i64 * largura as i64 / dw.max(1) as i64) as i32;
                        let ly = ((pt.y - dy) as i64 * altura as i64 / dh.max(1) as i64) as i32;
                        return (lx, ly);
                    }
                    return (pt.x, pt.y);
                }
            }
        }
    }
    (0, 0)
}

fn m_mouse_botao(obj: &NativeObject, args: &[Value]) -> NativeResult {
    let nome = a_str(args, 0)?;
    #[cfg(windows)]
    {
        if !janela_focada(obj) { return Ok(Value::Bool(false)); }
        let vk = match nome.as_str() {
            "esquerda" => 0x01,
            "direita" => 0x02,
            "meio" => 0x04,
            _ => return Err(err_valor(format!("mouse_botao_pressionado: botão desconhecido '{}'", nome))),
        };
        return Ok(Value::Bool(unsafe { win::GetAsyncKeyState(vk) } < 0));
    }
    #[cfg(not(windows))]
    {
        let _ = nome;
        Err(err_valor("mouse_botao_pressionado indisponível nesta plataforma".to_string()))
    }
}

fn vk_de_nome(nome: &str) -> Result<i32, NativeError> {
    let n = nome.to_lowercase();
    let base = match n.as_str() {
        "espaço" | "espaco" => 32,
        "enter" | "retorno" => 13,
        "escape" => 27,
        "cima" => 38,
        "baixo" => 40,
        "esquerda" => 37,
        "direita" => 39,
        "shift" => 16,
        "control" => 17,
        "alt" => 18,
        "tab" => 9,
        "voltar" => 8,
        _ => {
            let mut chars = n.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) if c.is_ascii_lowercase() => c.to_ascii_uppercase() as i32,
                (Some(c), None) if c.is_ascii_digit() => c as i32,
                _ => return Err(err_valor(format!("tecla_pressionada: tecla desconhecida '{}'", nome))),
            }
        }
    };
    Ok(base)
}

/// A janela é a janela em primeiro plano (focada)? Sem foco, teclas e
/// botões de mouse são ignorados (GetAsyncKeyState é global do sistema).
#[cfg(windows)]
fn janela_focada(obj: &NativeObject) -> bool {
    let inner = inner_mut(obj);
    !inner.fechada && inner.hwnd != 0 && unsafe { win::GetForegroundWindow() } == inner.hwnd
}

#[cfg(not(windows))]
fn janela_focada(_obj: &NativeObject) -> bool { false }

fn tecla_nivel(obj: &NativeObject, nome: &str) -> Result<bool, NativeError> {
    let vk = vk_de_nome(nome)?;
    #[cfg(windows)]
    {
        if !janela_focada(obj) { return Ok(false); }
        return Ok(unsafe { win::GetAsyncKeyState(vk) } < 0);
    }
    #[cfg(not(windows))]
    {
        let _ = vk;
        Err(err_valor("tecla indisponível nesta plataforma".to_string()))
    }
}

/// Nível: verdadeiro enquanto a tecla está pressionada (e a janela focada).
fn m_tecla(obj: &NativeObject, args: &[Value]) -> NativeResult {
    let nome = a_str(args, 0)?;
    Ok(Value::Bool(tecla_nivel(obj, &nome)?))
}

/// Borda de subida: verdadeiro só no quadro em que a tecla foi de
/// OFF para ON (comparado com a última sondagem da mesma tecla).
fn m_tecla_borda(obj: &NativeObject, args: &[Value]) -> NativeResult {
    let nome = a_str(args, 0)?;
    let atual = tecla_nivel(obj, &nome)?;
    let chave = nome.to_lowercase();
    let mut inner = inner_mut(obj);
    let antes = inner.estado_teclas.get(&chave).copied().unwrap_or(false);
    inner.estado_teclas.insert(chave, atual);
    Ok(Value::Bool(atual && !antes))
}

/// Tamanho atual da área-cliente da janela (pode diferir do buffer
/// lógico quando o usuário maximiza/redimensiona a janela).
#[cfg(windows)]
fn tamanho_cliente(hwnd: isize) -> (i32, i32) {
    let mut rect = win::RECT { left: 0, top: 0, right: 0, bottom: 0 };
    let ok = unsafe { win::GetClientRect(hwnd, &mut rect) };
    if ok == 0 { return (0, 0); }
    (rect.right - rect.left, rect.bottom - rect.top)
}

/// Recria o buffer lógico (pixels + DIB) em nova resolução, preservando
/// a interseção. Usado só por `redimensionar` explícito — maximizar a
/// janela NÃO muda o buffer (o mostrar estica via StretchBlt).
#[cfg(windows)]
fn recriar_buffer(inner: &mut JanelaInner, w: i32, h: i32) {
    unsafe {
        if inner.dib != 0 {
            win::DeleteObject(inner.dib);
            inner.dib = 0;
        }
        if inner.mem_dc != 0 {
            let info = win::BITMAPINFOHEADER {
                bi_size: 40, bi_width: w, bi_height: -h,
                bi_planes: 1, bi_bit_count: 32, bi_compression: 0,
                bi_size_image: 0, bi_x_pels_per_meter: 0, bi_y_pels_per_meter: 0,
                bi_clr_used: 0, bi_clr_important: 0,
            };
            let mut bits: *mut std::os::raw::c_void = std::ptr::null_mut();
            let dib = win::CreateDIBSection(inner.mem_dc, &info, win::DIB_RGB_COLORS, &mut bits, 0, 0);
            if dib != 0 {
                win::SelectObject(inner.mem_dc, dib);
                inner.dib = dib;
                inner.bits = bits as *mut u32;
            }
        }
    }
    let mut novos = vec![0u32; (w * h) as usize];
    let copia_x = w.min(inner.largura);
    let copia_y = h.min(inner.altura);
    let mut yy = 0;
    while yy < copia_y {
        let mut xx = 0;
        while xx < copia_x {
            novos[(yy * w + xx) as usize] = inner.pixels[(yy * inner.largura + xx) as usize];
            xx += 1;
        }
        yy += 1;
    }
    inner.pixels = novos;
    inner.largura = w;
    inner.altura = h;
}

#[cfg(not(windows))]
fn recriar_buffer(_inner: &mut JanelaInner, _w: i32, _h: i32) {}

fn m_redimensionar(obj: &NativeObject, args: &[Value]) -> NativeResult {
    let largura = arg_int(args, 0, "largura")?;
    let altura = arg_int(args, 1, "altura")?;
    if largura <= 0 || altura <= 0 {
        return Err(err_valor("redimensionar: largura e altura precisam ser positivas".to_string()));
    }
    #[cfg(windows)]
    {
        let hwnd = inner_mut(obj).hwnd;
        if hwnd != 0 {
            ajustar_para_cliente(hwnd, largura as i32, altura as i32);
            bombear(hwnd);
        }
        recriar_buffer(&mut inner_mut(obj), largura as i32, altura as i32);
        return Ok(Value::Null);
    }
    #[cfg(not(windows))]
    {
        let _ = obj;
        Err(err_valor("redimensionar indisponível nesta plataforma".to_string()))
    }
}

fn m_esperar_evento(obj: &NativeObject, args: &[Value]) -> NativeResult {
    let timeout = arg_int(args, 0, "tempo")?.max(0) as u64;
    #[cfg(windows)]
    {
        let hwnd = inner_mut(obj).hwnd;
        let fila = fila_de(hwnd);
        let fim = std::time::Instant::now() + std::time::Duration::from_millis(timeout);
        loop {
            bombear(hwnd);
            if let Some(mut ev) = fila.borrow_mut().pop_front() {
                if ev.tipo == "fechar" {
                    let mut inner = inner_mut(obj);
                    inner.fechada = true;
                }
                // Eventos de mouse vêm em coordenadas da área-cliente;
                // converte para o espaço lógico do buffer (como mouse_x/y).
                if ev.tipo == "mouse_mover" || ev.tipo == "mouse_botao" {
                    let inner = inner_mut(obj);
                    let (cw, ch) = tamanho_cliente(inner.hwnd);
                    if cw > 0 && ch > 0 && (cw != inner.largura || ch != inner.altura) {
                        let (dx, dy, dw, dh) = ret_destino(inner.largura, inner.altura, cw, ch);
                        ev.x = ((ev.x - dx) as i64 * inner.largura as i64 / dw.max(1) as i64) as i32;
                        ev.y = ((ev.y - dy) as i64 * inner.altura as i64 / dh.max(1) as i64) as i32;
                    }
                }
                return Ok(dict_evento(&ev));
            }
            if inner_mut(obj).fechada {
                return Ok(dict_evento(&EventoRaw { tipo: "fechar".to_string(), tecla: None, x: 0, y: 0, botao: None, pressionado: false }));
            }
            if timeout == 0 || std::time::Instant::now() >= fim {
                return Ok(Value::Null);
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (obj, timeout);
        Err(err_valor("esperar_evento indisponível nesta plataforma".to_string()))
    }
}

fn indice_pixel(inner: &JanelaInner, x: i64, y: i64) -> Result<usize, NativeError> {
    if x < 0 || y < 0 || x >= inner.largura as i64 || y >= inner.altura as i64 {
        return Err(NativeError::typed("Erro de Índice", format!("pixel ({}, {}) fora da janela {}x{}", x, y, inner.largura, inner.altura)));
    }
    Ok((y * inner.largura as i64 + x) as usize)
}

fn m_definir_pixel(obj: &NativeObject, args: &[Value]) -> NativeResult {
    let x = arg_int(args, 0, "x")?;
    let y = arg_int(args, 1, "y")?;
    let cor = cor_de(args, 2)?;
    let mut inner = inner_mut(obj);
    let idx = indice_pixel(&inner, x, y)?;
    inner.pixels[idx] = cor;
    Ok(Value::Null)
}

fn m_obter_pixel(obj: &NativeObject, args: &[Value]) -> NativeResult {
    let x = arg_int(args, 0, "x")?;
    let y = arg_int(args, 1, "y")?;
    let inner = inner_mut(obj);
    let idx = indice_pixel(&inner, x, y)?;
    Ok(Value::Int(inner.pixels[idx] as i64))
}

fn m_retangulo(obj: &NativeObject, args: &[Value]) -> NativeResult {
    let x = arg_int(args, 0, "x")?;
    let y = arg_int(args, 1, "y")?;
    let l = arg_int(args, 2, "largura")?;
    let a = arg_int(args, 3, "altura")?;
    let cor = cor_de(args, 4)?;
    let mut inner = inner_mut(obj);
    let largura = inner.largura as i64;
    let x0 = x.max(0);
    let y0 = y.max(0);
    let x1 = (x + l).min(largura);
    let y1 = (y + a).min(inner.altura as i64);
    let mut yy = y0;
    while yy < y1 {
        let mut xx = x0;
        while xx < x1 {
            inner.pixels[(yy * largura + xx) as usize] = cor;
            xx += 1;
        }
        yy += 1;
    }
    Ok(Value::Null)
}

fn m_mostrar(obj: &NativeObject) {
    #[cfg(windows)]
    {
        let mut inner = inner_mut(obj);
        if inner.fechada || inner.hwnd == 0 || inner.mem_dc == 0 || inner.bits.is_null() { return; }
        unsafe {
            let mut i = 0usize;
            while i < inner.pixels.len() {
                *inner.bits.add(i) = inner.pixels[i] | 0xFF00_0000;
                i += 1;
            }
            let dc = win::GetDC(inner.hwnd);
            // Letterbox: maximizou/redimensionou -> buffer centrado na
            // proporção, barras pretas nas sobras; senão, BitBlt 1:1.
            let (cw, ch) = tamanho_cliente(inner.hwnd);
            if cw > 0 && ch > 0 && (cw != inner.largura || ch != inner.altura) {
                let (dx, dy, dw, dh) = ret_destino(inner.largura, inner.altura, cw, ch);
                win::PatBlt(dc, 0, 0, cw, ch, 0x0000_0042); // BLACKNESS
                win::SetStretchBltMode(dc, 3); // COLORONCOLOR: sem tremulação de cor
                win::StretchBlt(dc, dx, dy, dw, dh, inner.mem_dc, 0, 0, inner.largura, inner.altura, win::SRCCOPY);
            } else {
                win::BitBlt(dc, 0, 0, inner.largura, inner.altura, inner.mem_dc, 0, 0, win::SRCCOPY);
            }
            win::ReleaseDC(inner.hwnd, dc);
        }
    }
    #[cfg(not(windows))]
    {
        let _ = obj;
    }
}

fn m_desenhar_imagem(obj: &NativeObject, args: &[Value]) -> NativeResult {
    let caminho = a_str(args, 0)?;
    let x = arg_int(args, 1, "x")?;
    let y = arg_int(args, 2, "y")?;
    let bytes = std::fs::read(&caminho)
        .map_err(|e| NativeError::typed("Erro de Arquivo", format!("não consegui ler '{}': {}", caminho, e)))?;
    let img = image::load_from_memory(&bytes)
        .map_err(|e| err_valor(format!("desenhar_imagem: não consegui decodificar '{}': {}", caminho, e)))?
        .to_rgba8();
    let (iw, ih) = (img.width() as i64, img.height() as i64);
    let mut inner = inner_mut(obj);
    let largura = inner.largura as i64;
    let altura = inner.altura as i64;
    let mut iy: i64 = 0;
    while iy < ih {
        let mut ix: i64 = 0;
        while ix < iw {
            let dx = x + ix;
            let dy = y + iy;
            if dx >= 0 && dy >= 0 && dx < largura && dy < altura {
                let p = img.get_pixel(ix as u32, iy as u32);
                let cor = ((p[0] as u32) << 16) | ((p[1] as u32) << 8) | (p[2] as u32);
                inner.pixels[(dy * largura + dx) as usize] = cor;
            }
            ix += 1;
        }
        iy += 1;
    }
    Ok(Value::Null)
}

pub fn install_janela_into(g: &Env) {
    g.define("janela_criar", Value::Native(Rc::new(|args| {
        let titulo = a_str(&args, 0)?;
        let largura = a_int(&args, 1)?;
        let altura = a_int(&args, 2)?;
        if largura <= 0 || altura <= 0 {
            return Err(err_valor("janela_criar: largura e altura precisam ser positivas".to_string()));
        }
        criar_janela(&titulo, largura as i32, altura as i32)
    })));
    g.define("janela_membro", Value::Native(Rc::new(|args| {
        match args.get(0) {
            Some(Value::NativeObject(o)) => {
                let nome = a_str(&args, 1)?;
                native_object_member(o, &nome)
                    .ok_or_else(|| NativeError::Msg(format!("'{}' não tem o método '{}'", o.type_name, nome)))
            }
            _ => Err(NativeError::Msg("janela_membro() espera um objeto nativo".to_string())),
        }
    })));
}
