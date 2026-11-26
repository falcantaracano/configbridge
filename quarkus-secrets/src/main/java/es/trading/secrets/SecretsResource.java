package es.trading.secrets;

import jakarta.inject.Inject;
import jakarta.ws.rs.GET;
import jakarta.ws.rs.Path;
import jakarta.ws.rs.Produces;
import jakarta.ws.rs.core.MediaType;

import org.eclipse.microprofile.config.Config;

/**
 * Prints several properties as plain text, to check by hand that Java (Quarkus) and Rust
 * (configbridge) read the same secrets. For local testing only.
 */
@Path("/secrets")
public class SecretsResource {

    private static final String[] PROPERTIES = { "my.secret", "rust.secret", "apikey", "password", "my.other.secret" };

    @Inject
    Config config;

    @GET
    @Produces(MediaType.TEXT_PLAIN)
    public String secrets() {
        StringBuilder sb = new StringBuilder();
        for (String name : PROPERTIES) {
            sb.append(name).append(" = ");
            try {
                sb.append(config.getOptionalValue(name, String.class).orElse("<does not exist>"));
            } catch (Exception e) {
                sb.append("<error: ").append(e.getClass().getSimpleName()).append(": ")
                        .append(e.getMessage()).append('>');
            }
            sb.append('\n');
        }
        return sb.toString();
    }
}
