//! Secret keys handlers: `${handler::value}`.
//!
//! Counterpart of `io.smallrye.config.SecretKeysHandler` in SmallRye Config 3.17.2: the handler has
//! a name and decodes (or decrypts) the text that follows `::`. The result is inserted into the value
//! as is (it is not expanded again).

/// Decoder of secret values.
pub trait SecretKeysHandler: Send + Sync {
    /// Name used in `${name::value}`.
    fn name(&self) -> &str;
    /// Decodes `secret`. The `Err` is propagated as `ConfigError::SecretHandler`.
    fn decode(&self, secret: &str) -> Result<String, String>;
}

/// Property that restricts the *discovered* handlers (`all` or absent = all of them; otherwise a
/// comma separated list). Handlers added with `with_secret_handler` are not filtered, like those of
/// `SmallRyeConfigBuilder.withSecretKeysHandlers`.
pub const SECRET_HANDLERS_KEY: &str = "smallrye.config.secret-handlers";

/// Read-only access to the configuration, used to initialize a handler (counterpart of
/// `ConfigSourceContext.getValue`): returns the expanded value, from any source (including Vault).
pub type SecretContext<'a> = &'a dyn Fn(&str) -> Option<String>;

/// Factory for lazily initialized handlers (`io.smallrye.config.SecretKeysHandlerFactory` together
/// with `LazySecretKeysHandler`): `create` is invoked the first time a value has to be decoded, so
/// the key can come from a dynamic source (OpenBao). If `create` fails nothing is stored and it is
/// retried on the next use.
pub trait SecretKeysHandlerFactory: Send + Sync {
    /// Name used in `${name::value}`.
    fn name(&self) -> &str;
    /// Creates the handler, reading whatever it needs from `ctx`.
    fn create(&self, ctx: SecretContext<'_>) -> Result<Box<dyn SecretKeysHandler>, String>;
}

/// Handler resolved at the time of use.
pub(crate) enum Registered {
    Ready(std::sync::Arc<dyn SecretKeysHandler>),
    Lazy {
        factory: std::sync::Arc<dyn SecretKeysHandlerFactory>,
        cell: std::sync::OnceLock<std::sync::Arc<dyn SecretKeysHandler>>,
    },
}

impl Registered {
    pub(crate) fn name(&self) -> &str {
        match self {
            Registered::Ready(h) => h.name(),
            Registered::Lazy { factory, .. } => factory.name(),
        }
    }

    pub(crate) fn decode(&self, secret: &str, ctx: SecretContext<'_>) -> Result<String, String> {
        match self {
            Registered::Ready(h) => h.decode(secret),
            Registered::Lazy { factory, cell } => {
                if let Some(h) = cell.get() {
                    return h.decode(secret);
                }
                let h: std::sync::Arc<dyn SecretKeysHandler> = factory.create(ctx)?.into();
                cell.get_or_init(|| h).decode(secret)
            }
        }
    }
}
