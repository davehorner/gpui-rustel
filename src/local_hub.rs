//! Optional in-process music hub, independent of the renderer and audio thread.
use std::{net::SocketAddr, sync::mpsc, thread, time::Duration};

pub struct LocalHub {
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    worker: Option<thread::JoinHandle<()>>,
}
impl LocalHub {
    pub fn start(tcp: SocketAddr) -> Result<Self, String> {
        if tcp.port() == 0 || tcp.port() > 65533 { return Err("Hub TCP port must be between 1 and 65533".into()); }
        let websocket = SocketAddr::new(tcp.ip(), tcp.port()+1);
        let http = SocketAddr::new(tcp.ip(), tcp.port()+2);
        let (ready_tx, ready_rx) = mpsc::sync_channel(1);
        let (stop, stopped) = tokio::sync::oneshot::channel();
        let worker = thread::Builder::new().name("rustel-local-hub".into()).spawn(move || {
            let result = tokio::runtime::Builder::new_current_thread().enable_all().build();
            let runtime = match result { Ok(runtime) => runtime, Err(error) => { let _=ready_tx.send(Err(error.to_string())); return; } };
            runtime.block_on(async {
                let tcp = tcp.to_string(); let websocket = websocket.to_string(); let http = http.to_string();
                tokio::select! {
                    result = music_link::hub::run(&tcp, &websocket, &http, || { let _=ready_tx.send(Ok(())); }) => {
                        if let Err(error) = result { let message=error.to_string(); let _=ready_tx.send(Err(message.clone())); eprintln!("Music hub stopped: {message}"); }
                    },
                    _ = stopped => {}
                }
            });
        }).map_err(|error|error.to_string())?;
        let hub = Self { stop: Some(stop), worker: Some(worker) };
        ready_rx.recv_timeout(Duration::from_secs(10)).map_err(|error|format!("Music hub startup: {error}"))??;
        eprintln!("Desktop music hub: TCP {tcp}, WebSocket {websocket}, Bespoke HTTP {http}");
        Ok(hub)
    }
}
impl Drop for LocalHub {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() { let _=stop.send(()); }
        if let Some(worker) = self.worker.take() { let _=worker.join(); }
    }
}

#[cfg(test)]
pub fn available_address() -> SocketAddr {
    for _ in 0..100 {
        let first=std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address=first.local_addr().unwrap();
        if address.port()>65533 {continue;}
        if let (Ok(_second),Ok(_third))=(std::net::TcpListener::bind((address.ip(),address.port()+1)),std::net::TcpListener::bind((address.ip(),address.port()+2))) { return address; }
    }
    panic!("No three adjacent test ports available")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read,Write};
    fn request(address: SocketAddr, request: &str) -> String {
        let mut stream=std::net::TcpStream::connect_timeout(&address,Duration::from_secs(2)).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let mut bytes=[0;4096];let count=stream.read(&mut bytes).unwrap();
        String::from_utf8_lossy(&bytes[..count]).into_owned()
    }
    #[test]
    fn local_hub_owns_http_websocket_and_releases_all_ports() {
        let address=available_address();
        let hub=LocalHub::start(address).unwrap();
        let http=SocketAddr::new(address.ip(),address.port()+2);
        assert!(request(http,"GET /sessions HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").contains("200 OK"));
        let websocket=SocketAddr::new(address.ip(),address.port()+1);
        assert!(request(websocket,"GET / HTTP/1.1\r\nHost: localhost\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n").contains("101 Switching Protocols"));
        assert!(LocalHub::start(address).is_err(),"A second desktop cannot silently steal an existing hub");
        drop(hub);
        for port in address.port()..=address.port()+2 {let _listener=std::net::TcpListener::bind((address.ip(),port)).expect("Desktop retained a hub port after shutdown");}
    }
}
