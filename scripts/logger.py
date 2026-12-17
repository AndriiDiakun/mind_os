from rich.console import Console
from rich.panel import Panel
from rich.table import Table

console = Console()


def log_header(title: str, subtitle: str = "") -> None:
    text = f"[bold cyan]{title}[/bold cyan]"
    if subtitle:
        text += f"\n[dim]{subtitle}[/dim]"
    console.print(Panel(text, border_style="blue", expand=False))


def log_info(message: str) -> None:
    console.print(f"[bold blue]ℹ️  INFO:[/bold blue] {message}")


def log_success(message: str) -> None:
    console.print(f"[bold green]✅ SUCCESS:[/bold green] {message}")


def log_warning(message: str) -> None:
    console.print(f"[bold yellow]⚠️  WARNING:[/bold yellow] {message}")


def log_error(message: str) -> None:
    console.print(f"[bold red]❌ ERROR:[/bold red] {message}")


def log_step(step_name: str) -> None:
    console.print(f"[bold magenta]▶ {step_name}...[/bold magenta]")


def log_table(title: str, rows: list[tuple[str, str, str]]) -> None:
    table = Table(title=title, border_style="cyan")
    table.add_column("Component", style="bold white")
    table.add_column("Status", justify="center")
    table.add_column("Path / Details", style="dim")
    for name, status, details in rows:
        table.add_row(name, status, details)
    console.print(table)
